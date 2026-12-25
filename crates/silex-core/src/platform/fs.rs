//! 跨平台原子文件写入与带损坏恢复的 TOML 存储辅助原语。

use std::fs::{self, OpenOptions};
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};

use uuid::Uuid;

use crate::error::{CoreError, Result};

/// TOML 文本解析错误分类，用于决定损坏恢复时是否允许原样备份。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TomlParseError {
    /// 常规语法或结构损坏，可原样备份至 `.corrupted.bak`。
    Corrupted(String),
    /// 命中禁止落盘的明文敏感凭据，禁止原样备份原文件，必须执行脱敏隔离并清除原文件。
    SensitiveViolation(String),
}

/// 通用 TOML 存储加载结果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TomlLoadResult<T> {
    /// 从现有文件正常解析并加载。
    Loaded(T),
    /// 文件不存在，返回默认实例（不自动写盘）。
    CreatedDefault(T),
    /// 文件损坏或违规，已执行恢复并回退默认实例。
    Recovered {
        /// 回退后的默认值。
        value: T,
        /// 损坏备份或脱敏占位文件路径。
        backup_path: PathBuf,
        /// 触发恢复的底层诊断原因。
        reason: String,
    },
}

/// 以“UUID 临时文件 + `create_new` + `sync_all` + 原子重命名”方式安全写入字节数组。
///
/// 写入或重命名任意环节失败时会自动尽力清理临时文件，避免留下半成品残留。
pub fn write_bytes_atomic(path: &Path, content: &[u8]) -> Result<()> {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent).map_err(|source| io_err(parent, source))?;
    }

    let tmp_path = temp_file_path(path);
    let write_result = (|| -> std::io::Result<()> {
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&tmp_path)?;
        file.write_all(content)?;
        file.sync_all()?;
        // 显式关闭文件句柄，避免 Windows 下重命名或清理临时文件时触发占用冲突。
        drop(file);
        Ok(())
    })();

    if let Err(source) = write_result {
        let _ = fs::remove_file(&tmp_path);
        return Err(io_err(&tmp_path, source));
    }

    if let Err(source) = fs::rename(&tmp_path, path) {
        let _ = fs::remove_file(&tmp_path);
        return Err(io_err(path, source));
    }

    Ok(())
}

/// 以原子方式安全写入 UTF-8 文本文件。
pub fn write_text_atomic(path: &Path, content: &str) -> Result<()> {
    write_bytes_atomic(path, content.as_bytes())
}

/// 生成目标文件对应的 `.corrupted.bak` 备份路径。
#[must_use]
pub fn corrupted_backup_path(path: &Path) -> PathBuf {
    let mut backup = path.as_os_str().to_os_string();
    backup.push(".corrupted.bak");
    PathBuf::from(backup)
}

/// 将损坏文件移动为 `<原文件名>.corrupted.bak`（若旧备份存在则先移除）。
pub fn backup_corrupted_file(path: &Path) -> Result<PathBuf> {
    let backup_path = corrupted_backup_path(path);
    if let Err(source) = fs::remove_file(&backup_path)
        && source.kind() != ErrorKind::NotFound
    {
        return Err(io_err(&backup_path, source));
    }

    fs::rename(path, &backup_path).map_err(|source| io_err(path, source))?;
    Ok(backup_path)
}

/// 加载 TOML 文件并在损坏或违规时执行安全恢复。
///
/// - 文件缺失时返回 [`TomlLoadResult::CreatedDefault`]（不写盘）；
/// - 常规语法损坏或非法 UTF-8 时原样备份至 `.corrupted.bak`；
/// - 命中 [`TomlParseError::SensitiveViolation`] 时严禁原样备份原文件，
///   改为在备份位置写入不含原内容的脱敏说明，并清空后删除原文件。
pub fn load_toml_with_recovery<T, FParse, FDefault>(
    path: &Path,
    parse: FParse,
    default_value: FDefault,
) -> Result<TomlLoadResult<T>>
where
    FParse: FnOnce(&str) -> std::result::Result<T, TomlParseError>,
    FDefault: FnOnce() -> T,
{
    let raw = match fs::read_to_string(path) {
        Ok(content) => content,
        Err(err) if err.kind() == ErrorKind::NotFound => {
            return Ok(TomlLoadResult::CreatedDefault(default_value()));
        }
        Err(err) if err.kind() == ErrorKind::InvalidData => {
            let backup_path = backup_corrupted_file(path)?;
            return Ok(TomlLoadResult::Recovered {
                value: default_value(),
                backup_path,
                reason: err.to_string(),
            });
        }
        Err(source) => return Err(io_err(path, source)),
    };

    match parse(&raw) {
        Ok(value) => Ok(TomlLoadResult::Loaded(value)),
        Err(TomlParseError::Corrupted(reason)) => {
            let backup_path = backup_corrupted_file(path)?;
            Ok(TomlLoadResult::Recovered {
                value: default_value(),
                backup_path,
                reason,
            })
        }
        Err(TomlParseError::SensitiveViolation(reason)) => {
            let backup_path = quarantine_sensitive_file(path, &reason)?;
            Ok(TomlLoadResult::Recovered {
                value: default_value(),
                backup_path,
                reason,
            })
        }
    }
}

/// 对包含禁止明文密钥的原文件执行脱敏隔离并清除原文件。
fn quarantine_sensitive_file(path: &Path, reason: &str) -> Result<PathBuf> {
    let backup_path = corrupted_backup_path(path);
    let redacted_notice = format!(
        "# Redacted: original file removed due to forbidden sensitive fields\n# Reason: {reason}\n"
    );
    write_text_atomic(&backup_path, &redacted_notice)?;

    // 先覆写清空再移除原文件，避免明文凭据继续留在原始路径。
    let _ = fs::write(path, b"");
    if let Err(source) = fs::remove_file(path)
        && source.kind() != ErrorKind::NotFound
    {
        return Err(io_err(path, source));
    }
    Ok(backup_path)
}

/// 在目标文件同级目录生成带 UUID 后缀的唯一临时文件路径。
fn temp_file_path(path: &Path) -> PathBuf {
    let file_name = path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("file");
    let tmp_name = format!(".{file_name}.{}.tmp", Uuid::new_v4());
    match path.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent.join(tmp_name),
        _ => PathBuf::from(tmp_name),
    }
}

/// 包装路径关联的标准 I/O 错误。
fn io_err(path: &Path, source: std::io::Error) -> CoreError {
    CoreError::Io {
        path: path.to_path_buf(),
        source,
    }
}

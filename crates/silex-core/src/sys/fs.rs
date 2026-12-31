//! 跨平台原子文件写入与带损坏恢复的 TOML 存储辅助原语。

use std::ffi::OsString;
use std::fs::{self, OpenOptions};
use std::io::{ErrorKind, Write};
use std::path::{Component, Path, PathBuf};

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
        fs::create_dir_all(parent).map_err(|source| CoreError::io(parent, source))?;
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
        drop(fs::remove_file(&tmp_path));
        return Err(CoreError::io(&tmp_path, source));
    }

    if let Err(source) = fs::rename(&tmp_path, path) {
        drop(fs::remove_file(&tmp_path));
        return Err(CoreError::io(path, source));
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
        return Err(CoreError::io(&backup_path, source));
    }

    fs::rename(path, &backup_path).map_err(|source| CoreError::io(path, source))?;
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
        Err(source) => return Err(CoreError::io(path, source)),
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
    if let Err(err) = fs::write(path, b"") {
        tracing::debug!(path = %path.display(), error = %err, "覆写敏感文件失败，继续尝试删除");
    }
    if let Err(source) = fs::remove_file(path)
        && source.kind() != ErrorKind::NotFound
    {
        return Err(CoreError::io(path, source));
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

/// 判断字符串是否带有 Windows 驱动器前缀（如 `C:/...`、`c:\...` 或 `C:foo`）。
///
/// `std::path::Component::Prefix` 仅在 Windows 上生效，此处显式检查以确保 Linux/macOS
/// 上同样拒绝归档或清单内携带盘符前缀的路径或符号链接目标。
fn has_windows_drive_prefix(raw: &str) -> bool {
    let bytes = raw.as_bytes();
    bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':'
}

/// 校验并规范化安全相对路径，统一拦截空路径、空段、`.`、`..`、绝对路径、驱动器前缀与控制字符。
///
/// 反斜杠 `\` 会先统一归一化为 `/`，再逐段校验并返回安全的相对 [`PathBuf`]。
pub fn validate_relative_path(raw: &str) -> Result<PathBuf> {
    if raw.is_empty() || raw.chars().any(char::is_control) {
        return Err(CoreError::InvalidConfig {
            detail: format!("unsafe relative path: '{raw}'"),
        });
    }

    let normalized = raw.replace('\\', "/");
    if normalized.starts_with('/') || has_windows_drive_prefix(&normalized) {
        return Err(CoreError::InvalidConfig {
            detail: format!("unsafe relative path: '{raw}'"),
        });
    }

    let mut clean = PathBuf::new();
    for segment in normalized.split('/') {
        if segment.is_empty()
            || segment == "."
            || segment == ".."
            || has_windows_drive_prefix(segment)
        {
            return Err(CoreError::InvalidConfig {
                detail: format!("unsafe relative path segment '{segment}' in '{raw}'"),
            });
        }
        clean.push(segment);
    }

    if clean.as_os_str().is_empty() {
        return Err(CoreError::InvalidConfig {
            detail: format!("empty relative path: '{raw}'"),
        });
    }

    for comp in clean.components() {
        if !matches!(comp, Component::Normal(_)) {
            return Err(CoreError::InvalidConfig {
                detail: format!("unsafe relative path: '{raw}'"),
            });
        }
    }

    Ok(clean)
}

/// 基于 [`validate_relative_path`] 校验相对路径并安全拼接到 `base` 目录。
pub fn join_safe_relative_path(base: &Path, raw: &str) -> Result<PathBuf> {
    let rel = validate_relative_path(raw)?;
    Ok(base.join(rel))
}

/// 校验符号链接目标路径，确保相对 `link_rel` 词法解析后严格落在目标根目录内部。
///
/// 禁止绝对路径、驱动器前缀、空目标、指向根目录自身，以及通过 `..` 逃逸出目标根目录。
pub fn validate_symlink_target(link_rel: &Path, raw_target: &str) -> Result<PathBuf> {
    if raw_target.is_empty() {
        return Err(CoreError::InvalidConfig {
            detail: format!("empty symlink target for '{}'", link_rel.display()),
        });
    }

    let normalized = raw_target.replace('\\', "/");
    if has_windows_drive_prefix(&normalized) {
        return Err(CoreError::InvalidConfig {
            detail: format!(
                "absolute symlink target is forbidden: '{}' -> '{raw_target}'",
                link_rel.display()
            ),
        });
    }
    let mut stack: Vec<OsString> = Vec::new();
    if let Some(parent) = link_rel.parent() {
        for comp in parent.components() {
            match comp {
                Component::Normal(part) => stack.push(part.to_os_string()),
                Component::CurDir => {}
                Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                    return Err(CoreError::InvalidConfig {
                        detail: format!("unsafe symlink base path: '{}'", link_rel.display()),
                    });
                }
            }
        }
    }

    for comp in Path::new(&normalized).components() {
        match comp {
            Component::Normal(part) => stack.push(part.to_os_string()),
            Component::CurDir => {}
            Component::ParentDir => {
                if stack.pop().is_none() {
                    return Err(CoreError::InvalidConfig {
                        detail: format!(
                            "symlink target escapes runtime root: '{}' -> '{raw_target}'",
                            link_rel.display()
                        ),
                    });
                }
            }
            Component::RootDir | Component::Prefix(_) => {
                return Err(CoreError::InvalidConfig {
                    detail: format!(
                        "absolute symlink target is forbidden: '{}' -> '{raw_target}'",
                        link_rel.display()
                    ),
                });
            }
        }
    }

    if stack.is_empty() {
        return Err(CoreError::InvalidConfig {
            detail: format!(
                "symlink target points to runtime root: '{}' -> '{raw_target}'",
                link_rel.display()
            ),
        });
    }

    Ok(stack.into_iter().collect())
}

/// 在 Unix 平台上安全创建经校验的符号链接，并禁止经过已有符号链接祖先目录创建条目。
#[cfg(unix)]
pub fn create_validated_symlink(dest_dir: &Path, link_rel: &Path, raw_target: &str) -> Result<()> {
    validate_symlink_target(link_rel, raw_target)?;

    let mut cur = dest_dir.to_path_buf();
    if let Some(parent) = link_rel.parent() {
        for comp in parent.components() {
            if let Component::Normal(part) = comp {
                cur.push(part);
                if let Ok(meta) = fs::symlink_metadata(&cur)
                    && meta.file_type().is_symlink()
                {
                    return Err(CoreError::InvalidConfig {
                        detail: format!(
                            "refusing to create symlink through symlink ancestor: '{}'",
                            link_rel.display()
                        ),
                    });
                }
            }
        }
    }

    let out_path = dest_dir.join(link_rel);
    if let Some(parent) = out_path.parent() {
        fs::create_dir_all(parent).map_err(|source| CoreError::io(parent, source))?;
    }
    let _ = fs::remove_file(&out_path);
    std::os::unix::fs::symlink(raw_target, &out_path)
        .map_err(|source| CoreError::io(&out_path, source))
}

#[cfg(test)]
#[path = "../../tests/unit/sys/fs.rs"]
mod tests;

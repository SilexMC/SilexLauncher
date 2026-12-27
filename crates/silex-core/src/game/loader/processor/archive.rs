//! 安装器归档（ZIP/JAR）安全路径校验、文本读取与有界解压辅助工具。

use std::fs::{self, File};
use std::io::{self, ErrorKind, Read};
use std::path::{Component, Path, PathBuf};

use zip::ZipArchive;

use crate::error::{CoreError, Result};
use crate::game::loader::io_err;

/// 归档内文本元数据读取上限（16 MiB）。
pub(crate) const MAX_ARCHIVE_TEXT_BYTES: u64 = 16 * 1024 * 1024;
/// 归档内单个文件安全提取上限（128 MiB）。
pub(crate) const MAX_ARCHIVE_ENTRY_BYTES: u64 = 128 * 1024 * 1024;
/// 单个安装器归档内累计安全提取预算（512 MiB），防范多条目解压炸弹。
pub(crate) const MAX_ARCHIVE_TOTAL_BYTES: u64 = 512 * 1024 * 1024;

/// 校验并安全拼接归档相对路径，严防 Zip Slip、绝对路径、盘符冒号与控制字符。
pub(crate) fn join_safe_relative_path(root: &Path, raw_rel: &str) -> Result<PathBuf> {
    let trimmed = raw_rel.strip_prefix('/').unwrap_or(raw_rel);
    if trimmed.is_empty()
        || trimmed.ends_with('/')
        || trimmed.contains('\\')
        || trimmed.contains(':')
        || trimmed.chars().any(char::is_control)
    {
        return Err(CoreError::InvalidMetadata {
            detail: format!("unsafe archive relative path '{raw_rel}'"),
        });
    }
    let mut out = root.to_path_buf();
    for seg in trimmed.split('/') {
        if seg.is_empty() || seg == "." || seg == ".." || seg.contains(':') {
            return Err(CoreError::InvalidMetadata {
                detail: format!("unsafe archive path segment '{seg}' in '{raw_rel}'"),
            });
        }
        out.push(seg);
    }
    Ok(out)
}

/// 从 ZIP 归档读取 UTF-8 文本条目（带大小上限保护）。
pub(crate) fn read_zip_entry_string(
    archive: &mut ZipArchive<File>,
    entry_name: &str,
) -> Result<String> {
    let normalized = entry_name.strip_prefix('/').unwrap_or(entry_name);
    let _ = join_safe_relative_path(Path::new("zip_root"), normalized)?;
    let entry = archive
        .by_name(normalized)
        .map_err(|err| CoreError::InvalidMetadata {
            detail: format!("archive entry '{normalized}' not found: {err}"),
        })?;
    if entry.size() > MAX_ARCHIVE_TEXT_BYTES {
        return Err(CoreError::InvalidMetadata {
            detail: format!("archive entry '{normalized}' exceeds text size limit"),
        });
    }
    let mut buf = String::new();
    entry
        .take(MAX_ARCHIVE_TEXT_BYTES.saturating_add(1))
        .read_to_string(&mut buf)
        .map_err(|err| CoreError::InvalidMetadata {
            detail: format!("failed to read archive entry '{normalized}': {err}"),
        })?;
    if buf.len() as u64 > MAX_ARCHIVE_TEXT_BYTES {
        return Err(CoreError::InvalidMetadata {
            detail: format!("archive entry '{normalized}' exceeded max decoded size"),
        });
    }
    Ok(buf)
}

/// 安全解压安装器 JAR 内 `maven/...` 预置依赖至 `libraries_dir`，返回所有落盘路径（含累计解压预算）。
pub(crate) fn extract_embedded_maven_paths(
    archive: &mut ZipArchive<File>,
    libraries_dir: &Path,
) -> Result<Vec<PathBuf>> {
    let mut extracted = Vec::new();
    let mut total_bytes = 0u64;
    for idx in 0..archive.len() {
        let mut entry = archive
            .by_index(idx)
            .map_err(|err| CoreError::InvalidMetadata {
                detail: format!("failed to read zip entry at index {idx}: {err}"),
            })?;
        let name = entry
            .name()
            .map_err(|err| CoreError::InvalidMetadata {
                detail: format!("failed to decode zip entry name at index {idx}: {err}"),
            })?
            .into_owned();
        if entry.is_dir() || !name.starts_with("maven/") {
            continue;
        }
        let rel = match name.strip_prefix("maven/") {
            Some(rest) if !rest.is_empty() => rest,
            _ => continue,
        };
        let target = join_safe_relative_path(libraries_dir, rel)?;
        let remaining = MAX_ARCHIVE_TOTAL_BYTES.saturating_sub(total_bytes);
        let entry_limit = remaining.min(MAX_ARCHIVE_ENTRY_BYTES);
        let written = copy_zip_entry_to_file_bounded(&mut entry, &target, entry_limit)?;
        total_bytes = total_bytes.saturating_add(written);
        extracted.push(target);
    }
    Ok(extracted)
}

/// 安全解压安装器 JAR 内 `maven/...` 预置依赖至 `libraries_dir`。
pub fn extract_embedded_maven_files(
    archive: &mut ZipArchive<File>,
    libraries_dir: &Path,
) -> Result<usize> {
    Ok(extract_embedded_maven_paths(archive, libraries_dir)?.len())
}

/// 安全将 ZIP 条目流式写入目标文件（带单条目大小上限保护），返回实际写入字节数。
pub(crate) fn copy_zip_entry_to_file<R: Read>(entry: &mut R, target: &Path) -> Result<u64> {
    copy_zip_entry_to_file_bounded(entry, target, MAX_ARCHIVE_ENTRY_BYTES)
}

/// 安全将 ZIP 条目流式写入目标文件（按指定字节上限截断并回滚），返回实际写入字节数。
pub(crate) fn copy_zip_entry_to_file_bounded<R: Read>(
    entry: &mut R,
    target: &Path,
    max_bytes: u64,
) -> Result<u64> {
    if let Some(parent) = target.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent).map_err(|source| io_err(parent, source))?;
    }
    let mut out = File::create(target).map_err(|source| io_err(target, source))?;
    let limit = max_bytes.saturating_add(1);
    let copied =
        io::copy(&mut entry.take(limit), &mut out).map_err(|source| io_err(target, source))?;
    if copied > max_bytes {
        let _ = fs::remove_file(target);
        return Err(CoreError::InvalidMetadata {
            detail: format!(
                "archive entry exceeded max extraction size or cumulative budget at '{}'",
                target.display()
            ),
        });
    }
    out.sync_all().map_err(|source| io_err(target, source))?;
    Ok(copied)
}

/// 校验处理器输出路径严格位于允许目录内，阻断任意文件 SHA-1 Oracle 与符号链接逃逸。
pub(crate) fn validate_output_path_within_roots(
    path: &Path,
    allowed_roots: &[&Path],
) -> Result<PathBuf> {
    if path.as_os_str().is_empty() || path.to_string_lossy().chars().any(char::is_control) {
        return Err(CoreError::InvalidMetadata {
            detail: format!("unsafe processor output path '{}'", path.display()),
        });
    }
    if path.components().any(|c| matches!(c, Component::ParentDir)) {
        return Err(CoreError::InvalidMetadata {
            detail: format!(
                "processor output path '{}' must not contain '..'",
                path.display()
            ),
        });
    }
    let canonical_target = canonicalize_best_effort(path)?;
    for root in allowed_roots {
        let canonical_root = canonicalize_best_effort(root)?;
        if canonical_target.starts_with(&canonical_root) && canonical_target != canonical_root {
            return Ok(canonical_target);
        }
    }
    Err(CoreError::InvalidMetadata {
        detail: format!(
            "processor output path '{}' escapes allowed directories",
            path.display()
        ),
    })
}

/// 对可能尚未完全落盘的路径做尽力规范化，并拒绝悬空符号链接。
fn canonicalize_best_effort(path: &Path) -> Result<PathBuf> {
    let abs = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()
            .map_err(|source| io_err(path, source))?
            .join(path)
    };
    let normalized: PathBuf = abs
        .components()
        .filter(|c| !matches!(c, Component::CurDir))
        .collect();
    let mut cur = normalized.as_path();
    let mut trailing = Vec::new();
    loop {
        match fs::canonicalize(cur) {
            Ok(mut resolved) => {
                for segment in trailing.into_iter().rev() {
                    resolved.push(segment);
                }
                return Ok(resolved);
            }
            Err(err) if err.kind() == ErrorKind::NotFound => {
                if fs::symlink_metadata(cur)
                    .map(|m| m.file_type().is_symlink())
                    .unwrap_or(false)
                {
                    return Err(CoreError::InvalidMetadata {
                        detail: format!(
                            "dangling symlink in processor output path '{}'",
                            cur.display()
                        ),
                    });
                }
                let (Some(name), Some(parent)) = (cur.file_name(), cur.parent()) else {
                    return Err(io_err(path, err));
                };
                trailing.push(name.to_os_string());
                cur = parent;
            }
            Err(err) => return Err(io_err(cur, err)),
        }
    }
}

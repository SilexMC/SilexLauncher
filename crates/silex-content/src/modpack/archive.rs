//! `.mrpack` 清单读取与防 Zip Slip / Zip Bomb 安全解压工具。

use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::Path;

use zip::ZipArchive;

use crate::error::{ContentError, Result};
use crate::modpack::model::{
    MRPACK_INDEX_FILE_NAME, MrpackIndex, ParsedPackDependencies, parse_pack_dependencies,
};

/// `modrinth.index.json` 读取上限（16 MiB）。
const MAX_INDEX_BYTES: u64 = 16 * 1024 * 1024;

/// 读取并校验 `.mrpack` 内的 `modrinth.index.json` 与全部声明路径。
pub(crate) fn read_mrpack_index(
    mrpack_path: &Path,
) -> Result<(MrpackIndex, ParsedPackDependencies)> {
    let file = File::open(mrpack_path).map_err(|source| ContentError::Io {
        path: mrpack_path.to_path_buf(),
        source,
    })?;
    let mut archive = ZipArchive::new(file).map_err(|err| ContentError::Modpack {
        detail: format!("failed to open mrpack archive: {err}"),
    })?;

    let entry = archive
        .by_name(MRPACK_INDEX_FILE_NAME)
        .map_err(|err| ContentError::Modpack {
            detail: format!("missing or unreadable {MRPACK_INDEX_FILE_NAME}: {err}"),
        })?;
    if entry.size() > MAX_INDEX_BYTES {
        return Err(ContentError::Modpack {
            detail: format!(
                "{MRPACK_INDEX_FILE_NAME} exceeds size limit ({MAX_INDEX_BYTES} bytes)"
            ),
        });
    }

    let mut raw = Vec::new();
    entry
        .take(MAX_INDEX_BYTES + 1)
        .read_to_end(&mut raw)
        .map_err(|source| ContentError::Io {
            path: mrpack_path.to_path_buf(),
            source,
        })?;
    if raw.len() as u64 > MAX_INDEX_BYTES {
        return Err(ContentError::Modpack {
            detail: format!(
                "{MRPACK_INDEX_FILE_NAME} exceeds size limit ({MAX_INDEX_BYTES} bytes)"
            ),
        });
    }

    let index: MrpackIndex = serde_json::from_slice(&raw).map_err(|err| ContentError::Modpack {
        detail: format!("failed to parse {MRPACK_INDEX_FILE_NAME}: {err}"),
    })?;
    let deps = parse_pack_dependencies(&index)?;

    for item in &index.files {
        validate_mrpack_entry_path(&item.path)?;
    }

    Ok((index, deps))
}

/// 按顺序安全解压 `.mrpack` 内的 `overrides/` 与 `client-overrides/`（后者覆盖前者，忽略 `server-overrides/`）。
pub(super) fn extract_overrides(
    mrpack_path: &Path,
    target_instance_dir: &Path,
    max_total_bytes: u64,
) -> Result<usize> {
    let mut total_written = 0u64;
    let mut extracted_files = 0usize;

    for prefix in ["overrides/", "client-overrides/"] {
        extracted_files += extract_prefix_entries(
            mrpack_path,
            prefix,
            target_instance_dir,
            max_total_bytes,
            &mut total_written,
        )?;
    }

    Ok(extracted_files)
}

fn extract_prefix_entries(
    mrpack_path: &Path,
    prefix: &str,
    target_instance_dir: &Path,
    max_total_bytes: u64,
    total_written: &mut u64,
) -> Result<usize> {
    let file = File::open(mrpack_path).map_err(|source| ContentError::Io {
        path: mrpack_path.to_path_buf(),
        source,
    })?;
    let mut archive = ZipArchive::new(file).map_err(|err| ContentError::Modpack {
        detail: format!("failed to open mrpack archive: {err}"),
    })?;

    let mut extracted = 0usize;
    for idx in 0..archive.len() {
        let mut entry = archive.by_index(idx).map_err(|err| ContentError::Modpack {
            detail: format!("failed to read zip entry #{idx}: {err}"),
        })?;
        let raw_name = entry
            .name()
            .map_err(|err| ContentError::Modpack {
                detail: format!("failed to decode zip entry name #{idx}: {err}"),
            })?
            .replace('\\', "/");
        let Some(sub_rel) = raw_name.strip_prefix(prefix) else {
            continue;
        };
        if sub_rel.is_empty() || entry.is_dir() || raw_name.ends_with('/') {
            continue;
        }
        if is_zip_symlink(&entry) {
            return Err(ContentError::Modpack {
                detail: format!("refusing to extract symlink entry: {raw_name}"),
            });
        }

        let safe_rel = validate_mrpack_entry_path(sub_rel)?;
        let dest_path = target_instance_dir.join(&safe_rel);
        if let Some(parent) = dest_path.parent() {
            fs::create_dir_all(parent).map_err(|source| ContentError::Io {
                path: parent.to_path_buf(),
                source,
            })?;
        }

        let remaining = max_total_bytes.saturating_sub(*total_written);
        let written = copy_bounded(&mut entry, &dest_path, remaining, &raw_name)?;
        *total_written = total_written.saturating_add(written);
        extracted += 1;
    }

    Ok(extracted)
}

/// 校验 `.mrpack` 内相对路径合法性（拦截 `..`、盘符、绝对路径、控制字符与 NTFS ADS）。
pub(super) fn validate_mrpack_entry_path(raw: &str) -> Result<String> {
    if raw.trim().is_empty() {
        return Err(ContentError::Modpack {
            detail: "mrpack contains empty relative path".to_owned(),
        });
    }
    let normalized = raw.replace('\\', "/");
    let trimmed = normalized.trim_start_matches("./");
    if trimmed.contains(':') {
        return Err(ContentError::Modpack {
            detail: format!("unsafe mrpack path rejected: {raw}"),
        });
    }
    let safe_path =
        silex_core::sys::validate_relative_path(trimmed).map_err(|_| ContentError::Modpack {
            detail: format!("unsafe mrpack path rejected: {raw}"),
        })?;
    Ok(safe_path.to_string_lossy().replace('\\', "/"))
}

/// 使用剩余字节预算流式写盘，防止 Zip Bomb 耗尽磁盘空间。
fn copy_bounded<R: Read>(
    reader: &mut R,
    dest_path: &Path,
    remaining_budget: u64,
    entry_label: &str,
) -> Result<u64> {
    let mut out = File::create(dest_path).map_err(|source| ContentError::Io {
        path: dest_path.to_path_buf(),
        source,
    })?;
    let mut buf = [0u8; 64 * 1024];
    let mut written = 0u64;

    loop {
        let n = reader.read(&mut buf).map_err(|source| ContentError::Io {
            path: dest_path.to_path_buf(),
            source,
        })?;
        if n == 0 {
            break;
        }
        written = written.saturating_add(n as u64);
        if written > remaining_budget {
            drop(out);
            let _ = fs::remove_file(dest_path);
            return Err(ContentError::Modpack {
                detail: format!(
                    "mrpack overrides exceeded extraction budget while extracting '{entry_label}'"
                ),
            });
        }
        out.write_all(&buf[..n])
            .map_err(|source| ContentError::Io {
                path: dest_path.to_path_buf(),
                source,
            })?;
    }

    out.flush().map_err(|source| ContentError::Io {
        path: dest_path.to_path_buf(),
        source,
    })?;
    Ok(written)
}

/// 检查 ZIP 条目的 Unix 权限位是否声明为符号链接。
fn is_zip_symlink(entry: &zip::read::ZipFile<'_, File>) -> bool {
    entry
        .unix_mode()
        .is_some_and(|mode| (mode & 0o170000) == 0o120000)
}

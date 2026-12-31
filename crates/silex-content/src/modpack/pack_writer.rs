//! `.mrpack` 导出打包辅助：收集 `overrides/` 文件并原子写入 ZIP 归档。

use std::collections::HashSet;
use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use silex_core::instance::INSTANCE_MANIFEST_FILE_NAME;
use uuid::Uuid;
use zip::ZipWriter;
use zip::write::SimpleFileOptions;

use crate::error::{ContentError, Result};
use crate::modpack::archive::validate_mrpack_entry_path;
use crate::modpack::model::{ExportIncludeOptions, MRPACK_INDEX_FILE_NAME, MrpackIndex};
use crate::store::remove_file_forcing_writable;

/// 导出时始终跳过的顶层运行态/临时目录。
const EXCLUDED_DIRS: &[&str] = &["logs", "natives", "crash-reports", "webcache", "webcache2"];

/// 收集 `config/`、`options.txt`、`saves/` 及用户指定的额外 `overrides/` 路径。
pub(super) fn collect_exclusive_overrides(
    instance_dir: &Path,
    include: &ExportIncludeOptions,
    out: &mut Vec<(String, PathBuf)>,
) -> Result<()> {
    if include.instance.config {
        let cfg_dir = instance_dir.join("config");
        if cfg_dir.is_dir() {
            collect_dir_recursive(&cfg_dir, instance_dir, out)?;
        }
    }
    if include.instance.options_txt {
        let opts_file = instance_dir.join("options.txt");
        if opts_file.is_file() {
            out.push(("options.txt".to_owned(), opts_file));
        }
    }
    if include.instance.saves {
        let saves_dir = instance_dir.join("saves");
        if saves_dir.is_dir() {
            collect_dir_recursive(&saves_dir, instance_dir, out)?;
        }
    }
    for extra in &include.extra_paths {
        let safe_rel = validate_mrpack_entry_path(extra)?;
        let abs = instance_dir.join(&safe_rel);
        if abs.is_dir() {
            collect_dir_recursive(&abs, instance_dir, out)?;
        } else if abs.is_file() {
            out.push((safe_rel, abs));
        }
    }
    Ok(())
}

fn collect_dir_recursive(
    dir: &Path,
    instance_root: &Path,
    out: &mut Vec<(String, PathBuf)>,
) -> Result<()> {
    for entry in fs::read_dir(dir).map_err(|source| ContentError::Io {
        path: dir.to_path_buf(),
        source,
    })? {
        let entry = entry.map_err(|source| ContentError::Io {
            path: dir.to_path_buf(),
            source,
        })?;
        let file_type = entry.file_type().map_err(|source| ContentError::Io {
            path: entry.path(),
            source,
        })?;
        if file_type.is_symlink() {
            continue;
        }
        let path = entry.path();
        let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
            continue;
        };
        if file_type.is_dir() {
            if EXCLUDED_DIRS.contains(&name.to_ascii_lowercase().as_str()) {
                continue;
            }
            collect_dir_recursive(&path, instance_root, out)?;
        } else if file_type.is_file() {
            if name == INSTANCE_MANIFEST_FILE_NAME
                || name.starts_with(".silex-")
                || name.ends_with(".tmp")
                || name.ends_with(".part")
            {
                continue;
            }
            let rel = path
                .strip_prefix(instance_root)
                .map_err(|_| ContentError::Modpack {
                    detail: format!("override file escapes instance root: {}", path.display()),
                })?
                .to_string_lossy()
                .replace('\\', "/");
            out.push((rel, path));
        }
    }
    Ok(())
}

/// 将 `modrinth.index.json` 与全部 `overrides/` 条目原子写入目标 `.mrpack` 文件。
pub(super) fn write_mrpack_atomically(
    output_path: &Path,
    index: &MrpackIndex,
    overrides: &[(String, PathBuf)],
) -> Result<u64> {
    let parent = output_path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(parent).map_err(|source| ContentError::Io {
        path: parent.to_path_buf(),
        source,
    })?;
    let temp_path = parent.join(format!(".silex-export-{}.tmp", Uuid::new_v4()));

    let result = (|| -> Result<u64> {
        let file = File::create(&temp_path).map_err(|source| ContentError::Io {
            path: temp_path.clone(),
            source,
        })?;
        let mut zip = ZipWriter::new(file);
        let zip_opts =
            SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);

        let index_bytes =
            serde_json::to_vec_pretty(index).map_err(|err| ContentError::Modpack {
                detail: format!("failed to serialize {MRPACK_INDEX_FILE_NAME}: {err}"),
            })?;
        zip.start_file(MRPACK_INDEX_FILE_NAME, zip_opts)
            .map_err(|err| ContentError::Modpack {
                detail: format!("zip write error: {err}"),
            })?;
        zip.write_all(&index_bytes)
            .map_err(|source| ContentError::Io {
                path: temp_path.clone(),
                source,
            })?;

        let mut total_bytes = 0u64;
        let mut seen = HashSet::new();
        for (rel, abs) in overrides {
            if !seen.insert(rel.as_str()) {
                continue;
            }
            let entry_name = format!("overrides/{rel}");
            zip.start_file(&entry_name, zip_opts)
                .map_err(|err| ContentError::Modpack {
                    detail: format!("zip write error for '{entry_name}': {err}"),
                })?;
            let mut src = File::open(abs).map_err(|source| ContentError::Io {
                path: abs.clone(),
                source,
            })?;
            let copied = io::copy(&mut src, &mut zip).map_err(|source| ContentError::Io {
                path: temp_path.clone(),
                source,
            })?;
            total_bytes = total_bytes.saturating_add(copied);
        }

        let mut finished = zip.finish().map_err(|err| ContentError::Modpack {
            detail: format!("failed to finalize mrpack zip: {err}"),
        })?;
        finished.flush().map_err(|source| ContentError::Io {
            path: temp_path.clone(),
            source,
        })?;
        finished.sync_all().map_err(|source| ContentError::Io {
            path: temp_path.clone(),
            source,
        })?;
        drop(finished);

        fs::rename(&temp_path, output_path).map_err(|source| ContentError::Io {
            path: output_path.to_path_buf(),
            source,
        })?;
        Ok(total_bytes)
    })();

    if result.is_err() {
        drop(remove_file_forcing_writable(&temp_path));
    }
    result
}

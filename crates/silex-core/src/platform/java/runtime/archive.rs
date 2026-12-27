//! Java 运行时归档（`.zip` / `.tar.gz`）安全解压与原子落盘辅助。

use std::fs::File;
use std::io;
use std::path::{Component, Path, PathBuf};

use flate2::read::GzDecoder;
use tar::Archive;
use zip::ZipArchive;

use crate::error::{CoreError, Result};

/// 校验归档或清单内的相对路径，严禁路径穿越、绝对路径或驱动器前缀。
pub(super) fn validate_relative_path(raw: &str) -> Result<PathBuf> {
    let normalized = raw.replace('\\', "/");
    let mut clean = PathBuf::new();
    for comp in Path::new(&normalized).components() {
        match comp {
            Component::Normal(part) => clean.push(part),
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                return Err(CoreError::InvalidConfig {
                    detail: format!("unsafe relative runtime path: '{raw}'"),
                });
            }
        }
    }
    if clean.as_os_str().is_empty() {
        return Err(CoreError::InvalidConfig {
            detail: format!("empty runtime path: '{raw}'"),
        });
    }
    Ok(clean)
}

/// 将 `.zip` 或 `.tar.gz` 运行时归档安全解压至 `dest_dir`，并自动剥离单层公共顶层目录。
pub(super) fn extract_archive(archive_path: &Path, dest_dir: &Path, is_tar_gz: bool) -> Result<()> {
    std::fs::create_dir_all(dest_dir).map_err(|source| CoreError::Io {
        path: dest_dir.to_path_buf(),
        source,
    })?;

    if is_tar_gz {
        extract_tar_gz(archive_path, dest_dir)
    } else {
        extract_zip(archive_path, dest_dir)
    }
}

fn extract_zip(archive_path: &Path, dest_dir: &Path) -> Result<()> {
    let file = File::open(archive_path).map_err(|source| CoreError::Io {
        path: archive_path.to_path_buf(),
        source,
    })?;
    let mut archive = ZipArchive::new(file).map_err(|err| CoreError::InvalidConfig {
        detail: format!("failed to open java zip archive: {err}"),
    })?;

    let strip_prefix = detect_zip_common_prefix(&mut archive);

    for idx in 0..archive.len() {
        let mut entry = archive
            .by_index(idx)
            .map_err(|err| CoreError::InvalidConfig {
                detail: format!("failed to read zip entry #{idx}: {err}"),
            })?;
        let Ok(raw_name) = entry.name() else {
            continue;
        };
        let raw_name = raw_name.into_owned();
        let Ok(rel) = validate_relative_path(&raw_name) else {
            continue;
        };
        let stripped = match strip_prefix.as_deref() {
            Some(prefix) => match rel.strip_prefix(prefix) {
                Ok(rest) if !rest.as_os_str().is_empty() => rest.to_path_buf(),
                _ => continue,
            },
            None => rel,
        };
        let out_path = dest_dir.join(&stripped);
        if entry.is_dir() {
            std::fs::create_dir_all(&out_path).map_err(|source| CoreError::Io {
                path: out_path,
                source,
            })?;
            continue;
        }
        if let Some(parent) = out_path.parent() {
            std::fs::create_dir_all(parent).map_err(|source| CoreError::Io {
                path: parent.to_path_buf(),
                source,
            })?;
        }
        let mut out_file = File::create(&out_path).map_err(|source| CoreError::Io {
            path: out_path.clone(),
            source,
        })?;
        io::copy(&mut entry, &mut out_file).map_err(|source| CoreError::Io {
            path: out_path.clone(),
            source,
        })?;
        #[cfg(unix)]
        if let Some(mode) = entry.unix_mode() {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&out_path, std::fs::Permissions::from_mode(mode));
        }
    }
    Ok(())
}

fn detect_zip_common_prefix(archive: &mut ZipArchive<File>) -> Option<PathBuf> {
    let mut first_top: Option<PathBuf> = None;
    for idx in 0..archive.len() {
        let Ok(entry) = archive.by_index(idx) else {
            return None;
        };
        let Ok(raw_name) = entry.name() else {
            return None;
        };
        let Ok(rel) = validate_relative_path(raw_name.as_ref()) else {
            return None;
        };
        let top = PathBuf::from(rel.components().next()?.as_os_str());
        match &first_top {
            None => first_top = Some(top),
            Some(existing) if existing != &top => return None,
            Some(_) => {}
        }
    }
    first_top
}

fn extract_tar_gz(archive_path: &Path, dest_dir: &Path) -> Result<()> {
    let strip_prefix = detect_tar_gz_common_prefix(archive_path);
    let file = File::open(archive_path).map_err(|source| CoreError::Io {
        path: archive_path.to_path_buf(),
        source,
    })?;
    let mut archive = Archive::new(GzDecoder::new(file));

    let entries = archive.entries().map_err(|source| CoreError::Io {
        path: archive_path.to_path_buf(),
        source,
    })?;

    for entry_res in entries {
        let mut entry = entry_res.map_err(|source| CoreError::Io {
            path: archive_path.to_path_buf(),
            source,
        })?;
        let raw_path = entry
            .path()
            .map_err(|source| CoreError::Io {
                path: archive_path.to_path_buf(),
                source,
            })?
            .to_string_lossy()
            .into_owned();
        let Ok(rel) = validate_relative_path(&raw_path) else {
            continue;
        };
        let stripped = match strip_prefix.as_deref() {
            Some(prefix) => match rel.strip_prefix(prefix) {
                Ok(rest) if !rest.as_os_str().is_empty() => rest.to_path_buf(),
                _ => continue,
            },
            None => rel,
        };
        let out_path = dest_dir.join(&stripped);
        let entry_type = entry.header().entry_type();

        if entry_type.is_dir() {
            std::fs::create_dir_all(&out_path).map_err(|source| CoreError::Io {
                path: out_path,
                source,
            })?;
        } else if entry_type.is_symlink() {
            #[cfg(unix)]
            if let Ok(Some(target)) = entry.link_name() {
                if let Some(parent) = out_path.parent() {
                    std::fs::create_dir_all(parent).map_err(|source| CoreError::Io {
                        path: parent.to_path_buf(),
                        source,
                    })?;
                }
                let _ = std::fs::remove_file(&out_path);
                let _ = std::os::unix::fs::symlink(target.as_ref(), &out_path);
            }
        } else if entry_type.is_file() {
            if let Some(parent) = out_path.parent() {
                std::fs::create_dir_all(parent).map_err(|source| CoreError::Io {
                    path: parent.to_path_buf(),
                    source,
                })?;
            }
            let mut out_file = File::create(&out_path).map_err(|source| CoreError::Io {
                path: out_path.clone(),
                source,
            })?;
            io::copy(&mut entry, &mut out_file).map_err(|source| CoreError::Io {
                path: out_path.clone(),
                source,
            })?;
            #[cfg(unix)]
            if let Ok(mode) = entry.header().mode() {
                use std::os::unix::fs::PermissionsExt;
                let _ = std::fs::set_permissions(&out_path, std::fs::Permissions::from_mode(mode));
            }
        }
    }
    Ok(())
}

fn detect_tar_gz_common_prefix(archive_path: &Path) -> Option<PathBuf> {
    let file = File::open(archive_path).ok()?;
    let mut archive = Archive::new(GzDecoder::new(file));
    let entries = archive.entries().ok()?;
    let mut first_top: Option<PathBuf> = None;
    for entry_res in entries {
        let entry = entry_res.ok()?;
        let raw = entry.path().ok()?.to_string_lossy().into_owned();
        let rel = validate_relative_path(&raw).ok()?;
        let top = PathBuf::from(rel.components().next()?.as_os_str());
        match &first_top {
            None => first_top = Some(top),
            Some(existing) if existing != &top => return None,
            Some(_) => {}
        }
    }
    first_top
}

/// 将已就绪的临时目录原子提升为最终托管目录（若旧目录存在则先清理）。
pub(super) fn promote_staging_dir(staging_dir: &Path, final_dir: &Path) -> Result<()> {
    if final_dir.exists() {
        std::fs::remove_dir_all(final_dir).map_err(|source| CoreError::Io {
            path: final_dir.to_path_buf(),
            source,
        })?;
    }
    std::fs::rename(staging_dir, final_dir).map_err(|source| CoreError::Io {
        path: final_dir.to_path_buf(),
        source,
    })
}

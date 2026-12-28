//! Java 运行时归档（`.zip` / `.tar.gz`）流式下载、安全解压与原子落盘辅助。

use std::fs::File;
use std::io;
use std::path::{Component, Path, PathBuf};

use flate2::read::GzDecoder;
use tar::Archive;
use tokio::io::AsyncWriteExt;
use tokio_util::sync::CancellationToken;
use zip::ZipArchive;

use crate::error::{CoreError, Result};
use crate::java::runtime::manager::{JavaInstallPhase, JavaInstallProgress, JavaProgressCallback};
use crate::net::hash::{ExpectedHash, verify_file};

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

/// 按候选 URL 顺序流式下载归档文件至 `dest`，支持取消、字节进度回调与可选 SHA-256 校验。
pub(super) async fn download_archive_with_candidates(
    client: &reqwest::Client,
    candidates: &[String],
    dest: &Path,
    expected_size: Option<u64>,
    expected_hash: Option<ExpectedHash>,
    cancel: CancellationToken,
    progress: Option<JavaProgressCallback>,
) -> Result<()> {
    let mut last_err = String::new();
    let mut last_url = String::new();

    for url in candidates {
        if cancel.is_cancelled() {
            return Err(CoreError::Cancelled);
        }
        last_url = url.clone();

        let _ = tokio::fs::remove_file(dest).await;
        match stream_single_archive(client, url, dest, expected_size, &cancel, progress.as_ref())
            .await
        {
            Ok(()) => {
                if verify_file(dest, expected_size, expected_hash.as_ref()).await? {
                    return Ok(());
                }
                last_err = "archive checksum or size verification failed".to_owned();
            }
            Err(CoreError::Cancelled) => {
                let _ = tokio::fs::remove_file(dest).await;
                return Err(CoreError::Cancelled);
            }
            Err(err) => {
                last_err = err.to_string();
            }
        }
    }

    let _ = tokio::fs::remove_file(dest).await;
    Err(CoreError::DownloadFailed {
        url: last_url,
        path: dest.to_path_buf(),
        detail: last_err,
    })
}

async fn stream_single_archive(
    client: &reqwest::Client,
    url: &str,
    dest: &Path,
    expected_size: Option<u64>,
    cancel: &CancellationToken,
    progress: Option<&JavaProgressCallback>,
) -> Result<()> {
    let mut resp = tokio::select! {
        biased;
        () = cancel.cancelled() => return Err(CoreError::Cancelled),
        res = client.get(url).send() => res.map_err(|err| CoreError::DownloadFailed {
            url: url.to_owned(),
            path: dest.to_path_buf(),
            detail: format!("request error: {err}"),
        })?,
    };

    if !resp.status().is_success() {
        return Err(CoreError::DownloadFailed {
            url: url.to_owned(),
            path: dest.to_path_buf(),
            detail: format!("unexpected HTTP status {}", resp.status()),
        });
    }

    let total_bytes = expected_size.or_else(|| resp.content_length()).unwrap_or(0);
    let mut file = tokio::fs::File::create(dest)
        .await
        .map_err(|source| CoreError::Io {
            path: dest.to_path_buf(),
            source,
        })?;

    let mut downloaded: u64 = 0;
    let mut last_reported: u64 = 0;

    loop {
        let chunk = tokio::select! {
            biased;
            () = cancel.cancelled() => return Err(CoreError::Cancelled),
            res = resp.chunk() => res.map_err(|err| CoreError::DownloadFailed {
                url: url.to_owned(),
                path: dest.to_path_buf(),
                detail: format!("stream read error: {err}"),
            })?,
        };
        let Some(bytes) = chunk else {
            break;
        };
        file.write_all(&bytes)
            .await
            .map_err(|source| CoreError::Io {
                path: dest.to_path_buf(),
                source,
            })?;
        downloaded = downloaded.saturating_add(bytes.len() as u64);

        if let Some(cb) = progress
            && downloaded.saturating_sub(last_reported) >= 256 * 1024
        {
            last_reported = downloaded;
            let frac = if total_bytes > 0 {
                (downloaded as f32 / total_bytes as f32).clamp(0.0, 1.0)
            } else {
                0.5
            };
            cb(JavaInstallProgress {
                phase: JavaInstallPhase::Downloading,
                completed_files: 0,
                total_files: 1,
                downloaded_bytes: downloaded,
                total_bytes,
                fraction: 0.05 + frac * 0.85,
            });
        }
    }

    file.flush().await.map_err(|source| CoreError::Io {
        path: dest.to_path_buf(),
        source,
    })?;
    Ok(())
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

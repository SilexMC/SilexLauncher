//! Java 运行时归档（`.zip` / `.tar.gz`）流式下载、安全解压与原子落盘辅助。

use std::ffi::OsString;
use std::fs::File;
use std::io;
use std::path::{Component, Path, PathBuf};

use flate2::read::GzDecoder;
use tar::Archive;
use tokio::io::AsyncWriteExt;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;
use zip::ZipArchive;

use crate::error::{CoreError, Result};
use crate::java::runtime::manager::{JavaInstallPhase, JavaInstallProgress, JavaProgressCallback};
use crate::net::hash::{ExpectedHash, verify_file};

/// 判断字符串是否带有 Windows 驱动器前缀（如 `C:/...`、`c:\...` 或 `C:foo`）。
///
/// `std::path::Component::Prefix` 仅在 Windows 上生效，此处显式检查以确保 Linux/macOS
/// 上同样拒绝归档内携带盘符前缀的路径或符号链接目标。
fn has_windows_drive_prefix(raw: &str) -> bool {
    let bytes = raw.as_bytes();
    bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':'
}

/// 校验归档或清单内的相对路径，严禁路径穿越、绝对路径或驱动器前缀。
pub(super) fn validate_relative_path(raw: &str) -> Result<PathBuf> {
    let normalized = raw.replace('\\', "/");
    if has_windows_drive_prefix(&normalized) {
        return Err(CoreError::InvalidConfig {
            detail: format!("unsafe relative runtime path: '{raw}'"),
        });
    }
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

/// 校验符号链接目标路径，确保相对 `link_rel` 词法解析后严格落在目标根目录内部。
///
/// 禁止绝对路径、驱动器前缀、空目标、指向根目录自身，以及通过 `..` 逃逸出目标根目录。
pub(super) fn validate_symlink_target(link_rel: &Path, raw_target: &str) -> Result<PathBuf> {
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
pub(super) fn create_validated_symlink(
    dest_dir: &Path,
    link_rel: &Path,
    raw_target: &str,
) -> Result<()> {
    validate_symlink_target(link_rel, raw_target)?;

    let mut cur = dest_dir.to_path_buf();
    if let Some(parent) = link_rel.parent() {
        for comp in parent.components() {
            if let Component::Normal(part) = comp {
                cur.push(part);
                if let Ok(meta) = std::fs::symlink_metadata(&cur)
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
        std::fs::create_dir_all(parent).map_err(|source| CoreError::io(parent, source))?;
    }
    let _ = std::fs::remove_file(&out_path);
    std::os::unix::fs::symlink(raw_target, &out_path)
        .map_err(|source| CoreError::io(&out_path, source))
}

/// 按候选 URL 顺序流式下载归档文件至 `dest`，支持取消、字节进度回调与可选 SHA-256 校验。
pub(super) async fn download_archive_with_candidates(
    client: &reqwest::Client,
    candidates: &[String],
    dest: &Path,
    expected_size: Option<u64>,
    expected_hash: Option<ExpectedHash>,
    cancel: CancellationToken,
    progress: Option<&JavaProgressCallback>,
) -> Result<()> {
    let mut last_err = String::new();
    let mut last_url = "";

    for url in candidates {
        if cancel.is_cancelled() {
            return Err(CoreError::Cancelled);
        }
        last_url = url.as_str();

        let _ = tokio::fs::remove_file(dest).await;
        match stream_single_archive(client, url, dest, expected_size, &cancel, progress).await {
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
        url: last_url.to_owned(),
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
        let mut out_file =
            File::create(&out_path).map_err(|source| CoreError::io(&out_path, source))?;
        io::copy(&mut entry, &mut out_file).map_err(|source| CoreError::io(&out_path, source))?;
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

    // 延迟至所有普通文件与目录落盘后再统一创建符号链接，防止后续条目沿已创建的
    // 目录符号链接绕过 `validate_relative_path` 写入目标根目录外部。
    let mut pending_symlinks: Vec<(PathBuf, String)> = Vec::new();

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
            let Some(target) = entry.link_name().map_err(|source| CoreError::Io {
                path: archive_path.to_path_buf(),
                source,
            })?
            else {
                return Err(CoreError::InvalidConfig {
                    detail: format!("symlink entry missing target: '{}'", stripped.display()),
                });
            };
            let target_str = target.to_string_lossy().into_owned();
            validate_symlink_target(&stripped, &target_str)?;
            pending_symlinks.push((stripped, target_str));
        } else if entry_type.is_file() {
            if let Some(parent) = out_path.parent() {
                std::fs::create_dir_all(parent).map_err(|source| CoreError::Io {
                    path: parent.to_path_buf(),
                    source,
                })?;
            }
            let mut out_file =
                File::create(&out_path).map_err(|source| CoreError::io(&out_path, source))?;
            io::copy(&mut entry, &mut out_file)
                .map_err(|source| CoreError::io(&out_path, source))?;
            #[cfg(unix)]
            if let Ok(mode) = entry.header().mode() {
                use std::os::unix::fs::PermissionsExt;
                let _ = std::fs::set_permissions(&out_path, std::fs::Permissions::from_mode(mode));
            }
        }
    }

    #[cfg(unix)]
    for (link_rel, target) in pending_symlinks {
        create_validated_symlink(dest_dir, &link_rel, &target)?;
    }
    #[cfg(not(unix))]
    let _ = pending_symlinks;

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

/// 将已就绪的临时目录安全提升为最终托管目录，并支持失败回滚。
///
/// 若 `final_dir` 已存在，先将其整体重命名为同级 `.old` 备份目录，再将 `staging_dir`
/// 重命名为 `final_dir`：
/// - 若旧目录正被进程占用（如 Windows 下运行中的 Java），第一步重命名即整体失败，旧目录不受损；
/// - 若新目录提升失败，自动将 `.old` 备份回滚为 `final_dir`；
/// - 新目录就位后再尽力清理 `.old` 备份目录。
pub(super) fn promote_staging_dir(staging_dir: &Path, final_dir: &Path) -> Result<()> {
    if std::fs::symlink_metadata(final_dir).is_err() {
        return std::fs::rename(staging_dir, final_dir)
            .map_err(|source| CoreError::io(final_dir, source));
    }

    let backup_dir = backup_dir_path(final_dir);
    std::fs::rename(final_dir, &backup_dir).map_err(|source| CoreError::io(final_dir, source))?;

    if let Err(source) = std::fs::rename(staging_dir, final_dir) {
        if let Err(rollback_err) = std::fs::rename(&backup_dir, final_dir) {
            tracing::warn!(
                backup = %backup_dir.display(),
                final_dir = %final_dir.display(),
                error = %rollback_err,
                "failed to roll back previous Java runtime backup directory"
            );
        }
        return Err(CoreError::io(final_dir, source));
    }

    if let Err(err) = std::fs::remove_dir_all(&backup_dir) {
        tracing::warn!(
            backup = %backup_dir.display(),
            error = %err,
            "failed to remove previous Java runtime backup directory"
        );
    }
    Ok(())
}

fn backup_dir_path(final_dir: &Path) -> PathBuf {
    let name = final_dir
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("runtime");
    let backup_name = format!("{name}-{}.old", Uuid::new_v4());
    match final_dir.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent.join(backup_name),
        _ => PathBuf::from(backup_name),
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/java/runtime/archive.rs"]
mod tests;

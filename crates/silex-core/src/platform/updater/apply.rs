//! 更新包流式下载、完整性校验与跨平台安全自替换逻辑。
//!
//! Windows 下正在运行的可执行文件无法直接覆写，但允许同目录重命名：
//! 本模块采用「下载到临时文件 -> 校验 SHA-256 / 大小 / PE 魔数 -> 将当前 `.exe` 重命名为 `.old`
//! -> 将新 `.exe` 移至原位（失败则回滚）-> 拉起新进程 -> 下次启动自动清理 `.old`」的原子替换策略，
//! 无需弹出控制台脚本窗口，且最大程度避免杀毒软件误报。

use std::fs::File;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::Command;

use sha2::{Digest, Sha256};
use tokio::io::AsyncWriteExt;
use tokio_util::sync::CancellationToken;

use crate::error::{CoreError, Result};
use crate::platform::updater::github::ReleaseAsset;

/// 单次下载进度快照。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UpdateDownloadProgress {
    /// 已下载字节数。
    pub downloaded_bytes: u64,
    /// 总字节数（优先来自响应头 `Content-Length`，否则回退至资产元数据 `size`）。
    pub total_bytes: Option<u64>,
}

/// 流式下载 GitHub Release 资产到 `dest_path`，实时回调进度并支持取消与 SHA-256 校验。
pub async fn download_update_asset<F>(
    client: &reqwest::Client,
    asset: &ReleaseAsset,
    dest_path: &Path,
    cancel: &CancellationToken,
    mut on_progress: F,
) -> Result<PathBuf>
where
    F: FnMut(UpdateDownloadProgress),
{
    if let Some(parent) = dest_path.parent() {
        tokio::fs::create_dir_all(parent)
            .await
            .map_err(|source| CoreError::Io {
                path: parent.to_path_buf(),
                source,
            })?;
    }

    let part_path = append_extension(dest_path, "part");
    let _ = tokio::fs::remove_file(&part_path).await;

    let response = tokio::select! {
        () = cancel.cancelled() => return Err(CoreError::Cancelled),
        res = client.get(&asset.download_url).send() => res.map_err(|err| CoreError::DownloadFailed {
            url: asset.download_url.clone(),
            path: dest_path.to_path_buf(),
            detail: err.without_url().to_string(),
        })?,
    };

    if !response.status().is_success() {
        return Err(CoreError::DownloadFailed {
            url: asset.download_url.clone(),
            path: dest_path.to_path_buf(),
            detail: format!("HTTP {}", response.status().as_u16()),
        });
    }

    let total_bytes = response
        .content_length()
        .or_else(|| (asset.size > 0).then_some(asset.size));

    let mut file = tokio::fs::File::create(&part_path)
        .await
        .map_err(|source| CoreError::Io {
            path: part_path.clone(),
            source,
        })?;

    let mut hasher = Sha256::new();
    let mut downloaded_bytes = 0_u64;
    let mut resp = response;

    on_progress(UpdateDownloadProgress {
        downloaded_bytes: 0,
        total_bytes,
    });

    loop {
        let next_chunk = tokio::select! {
            () = cancel.cancelled() => {
                drop(file);
                let _ = tokio::fs::remove_file(&part_path).await;
                return Err(CoreError::Cancelled);
            }
            chunk = resp.chunk() => chunk,
        };

        let chunk = match next_chunk {
            Ok(Some(bytes)) => bytes,
            Ok(None) => break,
            Err(err) => {
                drop(file);
                let _ = tokio::fs::remove_file(&part_path).await;
                return Err(CoreError::DownloadFailed {
                    url: asset.download_url.clone(),
                    path: dest_path.to_path_buf(),
                    detail: err.without_url().to_string(),
                });
            }
        };

        if let Err(source) = file.write_all(&chunk).await {
            drop(file);
            let _ = tokio::fs::remove_file(&part_path).await;
            return Err(CoreError::Io {
                path: part_path,
                source,
            });
        }

        hasher.update(&chunk);
        downloaded_bytes = downloaded_bytes.saturating_add(chunk.len() as u64);
        on_progress(UpdateDownloadProgress {
            downloaded_bytes,
            total_bytes,
        });
    }

    file.flush().await.map_err(|source| CoreError::Io {
        path: part_path.clone(),
        source,
    })?;
    drop(file);

    // 校验文件大小（若资产元数据提供了非零 size）
    if asset.size > 0 && downloaded_bytes != asset.size {
        let _ = tokio::fs::remove_file(&part_path).await;
        return Err(CoreError::DownloadFailed {
            url: asset.download_url.clone(),
            path: dest_path.to_path_buf(),
            detail: format!(
                "size mismatch: expected {} bytes, got {} bytes",
                asset.size, downloaded_bytes
            ),
        });
    }

    // 校验 SHA-256（若 GitHub Release API 提供了 digest）
    if let Some(expected_sha256) = asset.sha256.as_deref() {
        let actual = hex_lower(&hasher.finalize());
        if actual != expected_sha256 {
            let _ = tokio::fs::remove_file(&part_path).await;
            return Err(CoreError::HashMismatch {
                path: dest_path.to_path_buf(),
                expected: expected_sha256.to_owned(),
                actual,
            });
        }
    }

    if dest_path.exists() {
        let _ = tokio::fs::remove_file(dest_path).await;
    }
    tokio::fs::rename(&part_path, dest_path)
        .await
        .map_err(|source| CoreError::Io {
            path: dest_path.to_path_buf(),
            source,
        })?;

    Ok(dest_path.to_path_buf())
}

/// 将已下载的更新包应用到当前运行的可执行文件并拉起新进程。
///
/// - Windows / Linux（含 `.AppImage`）：采用原子原地替换并重启新进程；
/// - macOS `.dmg`：调用系统 `open` 挂载并打开磁盘镜像，由用户按 macOS 标准方式拖入 `Applications`。
///
/// 调用方在收到 `Ok(())` 后应立即优雅退出当前旧进程（例如调用 `cx.quit()`）。
pub fn apply_downloaded_update(downloaded_path: &Path) -> Result<()> {
    let lower_name = downloaded_path
        .file_name()
        .map(|s| s.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();

    #[cfg(target_os = "macos")]
    if lower_name.ends_with(".dmg") {
        Command::new("open")
            .arg(downloaded_path)
            .spawn()
            .map_err(|source| CoreError::Io {
                path: downloaded_path.to_path_buf(),
                source,
            })?;
        return Ok(());
    }

    let current_exe = resolve_updatable_executable()?;

    let staged_new = append_extension(&current_exe, "new");
    let backup_old = append_extension(&current_exe, "old");

    // 清理可能遗留的临时文件
    let _ = std::fs::remove_file(&staged_new);

    // 若下载的是 ZIP 压缩包，则安全提取其中的可执行文件；否则直接复制到 .new
    if lower_name.ends_with(".zip") {
        extract_executable_from_zip(downloaded_path, &staged_new)?;
    } else {
        std::fs::copy(downloaded_path, &staged_new).map_err(|source| CoreError::Io {
            path: staged_new.clone(),
            source,
        })?;
    }

    // 校验新二进制头部，防止将损坏文件或 HTML 页面替换成可执行程序
    if let Err(err) = validate_executable_header(&staged_new) {
        let _ = std::fs::remove_file(&staged_new);
        return Err(err);
    }

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let perms = std::fs::Permissions::from_mode(0o755);
        std::fs::set_permissions(&staged_new, perms).map_err(|source| CoreError::Io {
            path: staged_new.clone(),
            source,
        })?;
    }

    // 原地替换：先移除旧 .old，再将当前 exe 重命名为 .old，最后将 .new 重命名为当前 exe
    let _ = std::fs::remove_file(&backup_old);
    std::fs::rename(&current_exe, &backup_old).map_err(|source| {
        let _ = std::fs::remove_file(&staged_new);
        CoreError::Io {
            path: current_exe.clone(),
            source,
        }
    })?;

    if let Err(source) = std::fs::rename(&staged_new, &current_exe) {
        // 尽量回滚原可执行文件，避免启动器缺失
        let _ = std::fs::rename(&backup_old, &current_exe);
        let _ = std::fs::remove_file(&staged_new);
        return Err(CoreError::Io {
            path: current_exe,
            source,
        });
    }

    // 启动更新后的新版本进程
    let mut cmd = Command::new(&current_exe);
    if let Some(dir) = current_exe.parent() {
        cmd.current_dir(dir);
    }
    cmd.spawn().map_err(|source| CoreError::Io {
        path: current_exe,
        source,
    })?;

    Ok(())
}

/// 在启动器启动初期静默清理上次自更新遗留的 `.old` 与 `.new` 文件。
pub fn cleanup_old_binary() {
    let Ok(current_exe) = resolve_updatable_executable() else {
        return;
    };
    for ext in ["old", "new"] {
        let candidate = append_extension(&current_exe, ext);
        if candidate.exists() {
            if let Err(err) = std::fs::remove_file(&candidate) {
                tracing::debug!(
                    path = %candidate.display(),
                    %err,
                    "failed to remove leftover updater file"
                );
            } else {
                tracing::info!(
                    path = %candidate.display(),
                    "cleaned up leftover updater binary"
                );
            }
        }
    }
}

/// 从 ZIP 归档中安全提取主可执行文件到 `dest_path`。
fn extract_executable_from_zip(zip_path: &Path, dest_path: &Path) -> Result<()> {
    let file = File::open(zip_path).map_err(|source| CoreError::Io {
        path: zip_path.to_path_buf(),
        source,
    })?;
    let mut archive = zip::ZipArchive::new(file).map_err(|err| CoreError::InvalidMetadata {
        detail: format!("failed to open update zip archive: {err}"),
    })?;

    let mut chosen_index: Option<usize> = None;
    for i in 0..archive.len() {
        let entry = archive
            .by_index(i)
            .map_err(|err| CoreError::InvalidMetadata {
                detail: format!("failed to inspect zip entry {i}: {err}"),
            })?;
        if entry.is_dir() {
            continue;
        }
        let Some(enclosed) = entry.enclosed_name() else {
            continue;
        };
        let lower = enclosed
            .file_name()
            .map(|n| n.to_string_lossy().to_ascii_lowercase())
            .unwrap_or_default();

        #[cfg(target_os = "windows")]
        let is_exe = lower.ends_with(".exe");
        #[cfg(not(target_os = "windows"))]
        let is_exe = lower.contains("silex") && !lower.contains('.');

        if is_exe {
            chosen_index = Some(i);
            if lower.contains("silex") {
                break;
            }
        }
    }

    let index = chosen_index.ok_or_else(|| CoreError::InvalidMetadata {
        detail: "no executable binary found inside update zip archive".to_owned(),
    })?;

    let mut entry = archive
        .by_index(index)
        .map_err(|err| CoreError::InvalidMetadata {
            detail: format!("failed to read executable from zip: {err}"),
        })?;

    let mut out = File::create(dest_path).map_err(|source| CoreError::Io {
        path: dest_path.to_path_buf(),
        source,
    })?;
    std::io::copy(&mut entry, &mut out).map_err(|source| CoreError::Io {
        path: dest_path.to_path_buf(),
        source,
    })?;
    out.flush().map_err(|source| CoreError::Io {
        path: dest_path.to_path_buf(),
        source,
    })?;

    Ok(())
}

/// 校验新二进制文件头魔数，避免将错误页面或空文件替换为主程序。
fn validate_executable_header(path: &Path) -> Result<()> {
    let mut file = File::open(path).map_err(|source| CoreError::Io {
        path: path.to_path_buf(),
        source,
    })?;
    let mut header = [0_u8; 4];
    let n = file.read(&mut header).map_err(|source| CoreError::Io {
        path: path.to_path_buf(),
        source,
    })?;

    #[cfg(target_os = "windows")]
    {
        if n < 2 || header[0] != b'M' || header[1] != b'Z' {
            return Err(CoreError::InvalidMetadata {
                detail: "downloaded file is not a valid Windows executable (missing MZ header)"
                    .to_owned(),
            });
        }
    }
    #[cfg(target_os = "linux")]
    {
        if n < 4 || header != [0x7f, b'E', b'L', b'F'] {
            return Err(CoreError::InvalidMetadata {
                detail: "downloaded file is not a valid Linux ELF/AppImage executable".to_owned(),
            });
        }
    }
    #[cfg(not(any(target_os = "windows", target_os = "linux")))]
    {
        if n < 4 {
            return Err(CoreError::InvalidMetadata {
                detail: "downloaded file is truncated or empty".to_owned(),
            });
        }
    }

    Ok(())
}

/// 解析可原地替换的当前可执行文件路径。
///
/// 在 Linux AppImage 下优先返回 `$APPIMAGE` 环境变量指向的真实磁盘文件路径，
/// 避免尝试修改只读 FUSE 挂载目录 `/tmp/.mount_...`。
fn resolve_updatable_executable() -> Result<PathBuf> {
    #[cfg(target_os = "linux")]
    if let Some(appimage) = std::env::var_os("APPIMAGE")
        .map(PathBuf::from)
        .filter(|p| !p.as_os_str().is_empty())
    {
        return Ok(appimage);
    }

    std::env::current_exe().map_err(|source| CoreError::Io {
        path: PathBuf::from("current_exe"),
        source,
    })
}

/// 在原路径末尾追加 `.ext` 后缀（保留原有扩展名，例如 `silex-app.exe` -> `silex-app.exe.old`）。
fn append_extension(path: &Path, suffix: &str) -> PathBuf {
    let mut os = path.as_os_str().to_os_string();
    os.push(".");
    os.push(suffix);
    PathBuf::from(os)
}

fn hex_lower(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        use std::fmt::Write as _;
        let _ = write!(&mut out, "{b:02x}");
    }
    out
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::{append_extension, hex_lower, validate_executable_header};

    #[test]
    fn appends_suffix_preserving_existing_extension() {
        let p = Path::new("C:/Apps/silex-app.exe");
        assert_eq!(
            append_extension(p, "old"),
            Path::new("C:/Apps/silex-app.exe.old")
        );
    }

    #[test]
    fn validates_executable_magic_bytes() {
        let dir = std::env::temp_dir().join(format!("silex-updater-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();

        let bad = dir.join("bad.exe");
        std::fs::write(&bad, b"<html>404</html>").unwrap();
        #[cfg(any(target_os = "windows", target_os = "linux"))]
        assert!(validate_executable_header(&bad).is_err());

        let good = dir.join("good.bin");
        #[cfg(target_os = "linux")]
        std::fs::write(&good, b"\x7fELFdummy").unwrap();
        #[cfg(not(target_os = "linux"))]
        std::fs::write(&good, b"MZ\x90\x00dummy").unwrap();
        assert!(validate_executable_header(&good).is_ok());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn formats_hex_lowercase() {
        assert_eq!(hex_lower(&[0x00, 0xab, 0xff]), "00abff");
    }
}

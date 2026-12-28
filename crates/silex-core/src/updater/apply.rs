//! 更新包流式下载与完整性校验调度。

use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};
use tokio::io::AsyncWriteExt;
use tokio_util::sync::CancellationToken;

use crate::error::{CoreError, Result};
use crate::updater::github::ReleaseAsset;
use crate::updater::replace::append_extension;
#[cfg(test)]
use crate::updater::replace::validate_executable_header;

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

fn hex_lower(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        use std::fmt::Write as _;
        let _ = write!(&mut out, "{b:02x}");
    }
    out
}

#[cfg(test)]
#[path = "../../tests/unit/updater/apply.rs"]
mod tests;

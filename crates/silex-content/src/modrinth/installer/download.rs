//! 流式远程文件下载与 SHA-512 / SHA-1 / 字节大小联合校验辅助模块。

use std::path::{Path, PathBuf};

use sha1::{Digest as _, Sha1};
use sha2::Sha512;
use silex_core::CoreError;
use tokio::io::AsyncWriteExt as _;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use crate::error::{ContentError, Result};
use crate::modrinth::installer::ModrinthInstaller;
use crate::modrinth::model::VersionFile;
use crate::store::{IndexedBlob, ResourceKind, remove_file_forcing_writable, validate_file_name};

/// 单个内容下载临时目录名（位于 `resources/blobs/.tmp` 下）。
const TEMP_SUBDIR: &str = ".tmp";

impl ModrinthInstaller {
    /// 下载单个 [`VersionFile`] 至全局 `resources/blobs/` 并登记索引（已存在同 SHA-512 则秒跳过）。
    pub(crate) async fn download_file_to_blob(
        &self,
        file: &VersionFile,
        hint_kind: ResourceKind,
        modrinth: Option<(&str, &str)>,
        cancel: CancellationToken,
    ) -> Result<(IndexedBlob, bool)> {
        self.download_file_to_blob_with_progress(file, hint_kind, modrinth, &cancel, None)
            .await
    }

    pub(super) async fn download_file_to_blob_with_progress(
        &self,
        file: &VersionFile,
        hint_kind: ResourceKind,
        modrinth: Option<(&str, &str)>,
        cancel: &CancellationToken,
        on_progress: Option<&(dyn Fn(u64, Option<u64>) + Send + Sync)>,
    ) -> Result<(IndexedBlob, bool)> {
        validate_file_name(&file.filename)?;
        let expected_sha512 = file.hashes.sha512.trim().to_ascii_lowercase();
        let expected_sha1 = file.hashes.sha1.trim().to_ascii_lowercase();

        if !expected_sha512.is_empty() {
            let resources = self.resources.clone();
            let sha512_query = expected_sha512.clone();
            let modrinth_owned = modrinth.map(|(pid, vid)| (pid.to_owned(), vid.to_owned()));
            let existing = tokio::task::spawn_blocking(move || -> Result<Option<IndexedBlob>> {
                if let Some(existing) = resources.index().get_blob_by_sha512(&sha512_query)?
                    && resources.blobs().contains(&existing.hashes.sha256)?
                {
                    if let Some((pid, vid)) = modrinth_owned {
                        resources.index().update_modrinth_cache(
                            &existing.hashes.sha256,
                            Some(&pid),
                            Some(&vid),
                        )?;
                        let refreshed = resources
                            .index()
                            .get_blob_by_sha256(&existing.hashes.sha256)?
                            .unwrap_or(existing);
                        return Ok(Some(refreshed));
                    }
                    return Ok(Some(existing));
                }
                Ok(None)
            })
            .await
            .map_err(|err| ContentError::InvalidMetadata {
                detail: format!("blocking blob lookup task failed: {err}"),
            })??;
            if let Some(indexed) = existing {
                return Ok((indexed, true));
            }
        }

        let temp_dir = self.resources.blobs().blobs_dir().join(TEMP_SUBDIR);
        let mirror_candidates = self
            .client
            .mirror_provider()
            .and_then(|m| {
                m.resolve_candidates(silex_core::net::ResourceKind::CommunityCdn, &file.url)
                    .ok()
            })
            .filter(|list| !list.is_empty());
        let expected = ExpectedDownload {
            sha512: (!expected_sha512.is_empty()).then_some(expected_sha512.as_str()),
            sha1: (!expected_sha1.is_empty()).then_some(expected_sha1.as_str()),
            size: (file.size > 0).then_some(file.size),
        };
        let mut temp_path = None;
        let mut last_err = None;
        let fallback_slice = [file.url.as_str()];
        let (mirror_slice, fallback): (&[String], &[&str]) = match mirror_candidates.as_deref() {
            Some(list) => (list, &[]),
            None => (&[], &fallback_slice),
        };
        for url in mirror_slice
            .iter()
            .map(String::as_str)
            .chain(fallback.iter().copied())
        {
            match download_url_to_temp_verified_with_progress(
                self.client.http_client(),
                url,
                &temp_dir,
                expected,
                cancel,
                on_progress,
            )
            .await
            {
                Ok(path) => {
                    temp_path = Some(path);
                    break;
                }
                Err(err) if err.is_cancelled() => return Err(err),
                Err(err) => {
                    tracing::warn!(%err, %url, "modrinth cdn download attempt failed, trying fallback");
                    last_err = Some(err);
                }
            }
        }
        let temp_path = match temp_path {
            Some(path) => path,
            None => {
                return Err(last_err.unwrap_or_else(|| ContentError::ModrinthApi {
                    status: None,
                    url: file.url.clone(),
                    detail: "no download candidates available".to_owned(),
                }));
            }
        };

        let resources = self.resources.clone();
        let file_name = file.filename.clone();
        let modrinth_owned = modrinth.map(|(pid, vid)| (pid.to_owned(), vid.to_owned()));
        tokio::task::spawn_blocking(move || -> Result<(IndexedBlob, bool)> {
            let stored_res = resources.blobs().put_file(&temp_path);
            drop(remove_file_forcing_writable(&temp_path));
            let stored = stored_res?;

            let modrinth_ref = modrinth_owned
                .as_ref()
                .map(|(pid, vid)| (pid.as_str(), vid.as_str()));
            let indexed = resources.register_stored_blob(
                &stored,
                Path::new(&file_name),
                Some(hint_kind),
                modrinth_ref,
            )?;
            Ok((indexed, stored.deduplicated))
        })
        .await
        .map_err(|err| ContentError::InvalidMetadata {
            detail: format!("blocking blob registration task failed: {err}"),
        })?
    }
}

/// 单文件下载的预期完整性约束。
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct ExpectedDownload<'a> {
    /// 可选预期小写十六进制 SHA-512。
    pub(crate) sha512: Option<&'a str>,
    /// 可选预期小写十六进制 SHA-1。
    pub(crate) sha1: Option<&'a str>,
    /// 可选预期文件字节数。
    pub(crate) size: Option<u64>,
}

/// 将远程 URL 流式下载至临时目录并同步校验哈希与字节大小。
///
/// 失败或取消时会自动清理 `.part` 临时文件。
pub(crate) async fn download_url_to_temp_verified(
    client: &reqwest::Client,
    url: &str,
    temp_dir: &Path,
    expected: ExpectedDownload<'_>,
    cancel: &CancellationToken,
) -> Result<PathBuf> {
    download_url_to_temp_verified_with_progress(client, url, temp_dir, expected, cancel, None).await
}

/// 将远程 URL 流式下载至临时目录并实时回调 `(已下载字节数, 预期总字节数)`，同时校验哈希与字节大小。
///
/// 失败或取消时会自动清理 `.part` 临时文件。
pub(crate) async fn download_url_to_temp_verified_with_progress(
    client: &reqwest::Client,
    url: &str,
    temp_dir: &Path,
    expected: ExpectedDownload<'_>,
    cancel: &CancellationToken,
    on_progress: Option<&(dyn Fn(u64, Option<u64>) + Send + Sync)>,
) -> Result<PathBuf> {
    if cancel.is_cancelled() {
        return Err(ContentError::Core(CoreError::Cancelled));
    }
    let parsed_url = url::Url::parse(url).map_err(|err| ContentError::ModrinthApi {
        status: None,
        url: url.to_owned(),
        detail: format!("invalid download url: {err}"),
    })?;
    if !matches!(parsed_url.scheme(), "http" | "https") {
        return Err(ContentError::ModrinthApi {
            status: None,
            url: url.to_owned(),
            detail: format!("unsupported download url scheme '{}'", parsed_url.scheme()),
        });
    }

    tokio::fs::create_dir_all(temp_dir)
        .await
        .map_err(|source| ContentError::Io {
            path: temp_dir.to_path_buf(),
            source,
        })?;
    let temp_path = temp_dir.join(format!("{}.part", Uuid::new_v4()));

    let outcome = stream_and_verify(
        client,
        parsed_url,
        &temp_path,
        expected,
        cancel,
        on_progress,
    )
    .await;
    if outcome.is_err() {
        let cleanup_path = temp_path.clone();
        drop(
            tokio::task::spawn_blocking(move || remove_file_forcing_writable(&cleanup_path)).await,
        );
    }
    outcome.map(|()| temp_path)
}

async fn stream_and_verify(
    client: &reqwest::Client,
    url: url::Url,
    temp_path: &Path,
    expected: ExpectedDownload<'_>,
    cancel: &CancellationToken,
    on_progress: Option<&(dyn Fn(u64, Option<u64>) + Send + Sync)>,
) -> Result<()> {
    let mut response = tokio::select! {
        biased;
        () = cancel.cancelled() => return Err(ContentError::Core(CoreError::Cancelled)),
        resp = client.get(url.as_str()).send() => resp.map_err(|err| ContentError::ModrinthApi {
            status: err.status().map(|s| s.as_u16()),
            url: url.to_string(),
            detail: err.to_string(),
        })?,
    };

    if !response.status().is_success() {
        return Err(ContentError::ModrinthApi {
            status: Some(response.status().as_u16()),
            url: url.to_string(),
            detail: format!("download failed with status {}", response.status()),
        });
    }

    let total_size = expected.size.or_else(|| response.content_length());
    let mut out = tokio::fs::File::create(temp_path)
        .await
        .map_err(|source| ContentError::Io {
            path: temp_path.to_path_buf(),
            source,
        })?;
    let mut sha1 = Sha1::new();
    let mut sha512 = Sha512::new();
    let mut written = 0u64;

    loop {
        let chunk = tokio::select! {
            biased;
            () = cancel.cancelled() => return Err(ContentError::Core(CoreError::Cancelled)),
            next = response.chunk() => next.map_err(|err| ContentError::ModrinthApi {
                status: err.status().map(|s| s.as_u16()),
                url: url.to_string(),
                detail: err.to_string(),
            })?,
        };
        let Some(bytes) = chunk else {
            break;
        };
        out.write_all(&bytes)
            .await
            .map_err(|source| ContentError::Io {
                path: temp_path.to_path_buf(),
                source,
            })?;
        sha1.update(&bytes);
        sha512.update(&bytes);
        written = written.saturating_add(bytes.len() as u64);
        if let Some(cb) = on_progress {
            cb(written, total_size);
        }
    }
    out.flush().await.map_err(|source| ContentError::Io {
        path: temp_path.to_path_buf(),
        source,
    })?;
    out.sync_all().await.map_err(|source| ContentError::Io {
        path: temp_path.to_path_buf(),
        source,
    })?;

    if let Some(exp) = expected.sha512 {
        let actual = encode_lower_hex(&sha512.finalize());
        if !actual.eq_ignore_ascii_case(exp) {
            return Err(ContentError::Core(CoreError::HashMismatch {
                path: temp_path.to_path_buf(),
                expected: exp.to_ascii_lowercase(),
                actual,
            }));
        }
    }

    if let Some(exp) = expected.sha1 {
        let actual = encode_lower_hex(&sha1.finalize());
        if !actual.eq_ignore_ascii_case(exp) {
            return Err(ContentError::Core(CoreError::HashMismatch {
                path: temp_path.to_path_buf(),
                expected: exp.to_ascii_lowercase(),
                actual,
            }));
        }
    }

    if let Some(exp_size) = expected.size
        && written != exp_size
    {
        return Err(ContentError::InvalidMetadata {
            detail: format!("downloaded size mismatch: expected {exp_size}, actual {written}"),
        });
    }

    Ok(())
}

fn encode_lower_hex(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0x0f) as usize] as char);
    }
    out
}

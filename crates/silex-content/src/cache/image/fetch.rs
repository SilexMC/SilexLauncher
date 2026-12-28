//! [`ImageCache`] 远程拉取管线：单飞去重、条件请求 304 闭环、镜像候选回退与后台阻塞池转码落盘。

use std::fs;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use reqwest::StatusCode;
use silex_core::CoreError;
use tokio::sync::broadcast;
use tokio_util::sync::CancellationToken;
use tracing::{debug, warn};

use crate::cache::image::{CachedImage, ImageCache, InFlightMap, InFlightPayload, url_hash};
use crate::cache::image_codec::{
    transcode_icon_preserving_animation_with_backdrop, write_icon_atomically,
};
use crate::cache::metadata::ImageCacheRecord;
use crate::cache::schema::unix_timestamp_secs;
use crate::error::{ContentError, Result};

/// 本地可用于 `If-None-Match` 条件复检的存量缓存记录。
struct LocalRevalidation {
    record: ImageCacheRecord,
    local_path: PathBuf,
    etag: String,
}

/// 候选 URL 下载阶段的结果。
enum CandidateDownloadOutcome {
    /// 服务端返回 `304 Not Modified`，可直接复用本地磁盘文件。
    NotModified { etag: Option<String> },
    /// 服务端返回 `2xx` 新内容。
    Downloaded {
        raw_bytes: Vec<u8>,
        etag: Option<String>,
    },
}

impl ImageCache {
    /// 拉取远程图标、规范化转码并原子写入磁盘与索引库。
    ///
    /// - 同一 `source_url` 并发调用自动执行单飞去重；
    /// - 本地已有带 `ETag` 的缓存文件时自动附加 `If-None-Match`，命中 `304 Not Modified` 直接复用本地文件；
    /// - 拉取或转码失败时绝不删除磁盘上已有的旧缓存文件。
    pub async fn fetch_and_cache(
        &self,
        source_url: &str,
        cancel: CancellationToken,
    ) -> Result<CachedImage> {
        let (cached, _bytes) = self.fetch_and_cache_inner(source_url, cancel).await?;
        Ok(cached)
    }

    /// 拉取远程图标、规范化转码并落盘，同时直接返回已编码的内存字节与 `light_backdrop` 元数据，
    /// 避免调用方在落盘后再次 `spawn_blocking` 重读磁盘并二次解码。
    pub async fn fetch_and_cache_with_bytes(
        &self,
        source_url: &str,
        cancel: CancellationToken,
    ) -> Result<(CachedImage, Vec<u8>)> {
        let (cached, bytes) = self.fetch_and_cache_inner(source_url, cancel).await?;
        let owned = Arc::try_unwrap(bytes).unwrap_or_else(|shared| (*shared).clone());
        Ok((cached, owned))
    }

    async fn fetch_and_cache_inner(
        &self,
        source_url: &str,
        cancel: CancellationToken,
    ) -> Result<InFlightPayload> {
        if cancel.is_cancelled() {
            return Err(ContentError::Core(CoreError::Cancelled));
        }

        let hash = url_hash(source_url);

        // 单飞去重：若已有同 URL 正在拉取，直接订阅其广播结果
        let existing_rx = {
            let mut guard = self
                .in_flight
                .lock()
                .map_err(|_| ContentError::DatabaseLock)?;
            if let Some(tx) = guard.get(&hash) {
                Some(tx.subscribe())
            } else {
                let (tx, _rx) = broadcast::channel(1);
                guard.insert(hash.clone(), tx);
                None
            }
        };

        if let Some(mut rx) = existing_rx {
            return tokio::select! {
                () = cancel.cancelled() => Err(ContentError::Core(CoreError::Cancelled)),
                recv = rx.recv() => match recv {
                    Ok(Ok(payload)) => Ok(payload),
                    Ok(Err(detail)) => Err(ContentError::Cache { detail }),
                    Err(_) => Err(ContentError::Core(CoreError::Cancelled)),
                }
            };
        }

        // Leader 守卫：无论正常返回、错误还是 Future 被外部取消/Drop，都确保移除 in_flight 条目
        let mut guard = InFlightGuard {
            map: Arc::clone(&self.in_flight),
            key: hash.clone(),
            active: true,
        };

        let result = self
            .fetch_and_cache_leader(source_url, &hash, &cancel)
            .await;

        // 先从 in_flight 移除再广播，确保后续新请求不会订阅到已完成通道
        let tx = guard.take_sender();
        if let Some(tx) = tx {
            let payload = match &result {
                Ok(data) => Ok(data.clone()),
                Err(err) => Err(err.to_string()),
            };
            let _ = tx.send(payload);
        }

        result
    }

    /// 检查本地是否存在可用于 `If-None-Match` 条件复检的存量缓存记录及磁盘文件。
    fn load_revalidation_candidate(&self, hash: &str) -> Result<Option<LocalRevalidation>> {
        let Some(record) = self.cache.get_image_record(hash)? else {
            return Ok(None);
        };
        let Some(etag) = record
            .etag
            .as_deref()
            .map(str::trim)
            .filter(|v| !v.is_empty())
            .map(str::to_owned)
        else {
            return Ok(None);
        };
        let local_path = self.cache.images_dir().join(&record.rel_path);
        if !local_path.is_file() {
            return Ok(None);
        }
        Ok(Some(LocalRevalidation {
            record,
            local_path,
            etag,
        }))
    }

    /// 单飞 Leader 执行逻辑：限流 -> 条件请求/候选下载 -> 304 零覆写复用或阻塞池转码落盘 -> 更新数据库索引。
    async fn fetch_and_cache_leader(
        &self,
        source_url: &str,
        hash: &str,
        cancel: &CancellationToken,
    ) -> Result<InFlightPayload> {
        let _permit = tokio::select! {
            () = cancel.cancelled() => return Err(ContentError::Core(CoreError::Cancelled)),
            acq = Arc::clone(&self.semaphore).acquire_owned() => {
                acq.map_err(|_| ContentError::Core(CoreError::Cancelled))?
            }
        };

        let mut candidates = (self.url_resolver)(source_url);
        if candidates.is_empty() {
            candidates.push(source_url.to_owned());
        }

        let local_revalidation = self.load_revalidation_candidate(hash)?;
        let if_none_match = local_revalidation.as_ref().map(|item| item.etag.as_str());

        let outcome = self
            .download_from_candidates(&candidates, if_none_match, cancel)
            .await?;

        let (raw_bytes, etag) = match outcome {
            CandidateDownloadOutcome::NotModified { etag: new_etag } => {
                if let Some(local) = local_revalidation {
                    let path_for_read = local.local_path.clone();
                    let read_res = tokio::task::spawn_blocking(move || fs::read(&path_for_read))
                        .await
                        .map_err(|err| ContentError::Cache {
                            detail: format!("local cached image read worker failed: {err}"),
                        })?;

                    if let Ok(local_bytes) = read_res
                        && !local_bytes.is_empty()
                    {
                        self.cache
                            .touch_image_revalidated(hash, new_etag.as_deref())?;
                        debug!(
                            url_hash = %hash,
                            path = %local.local_path.display(),
                            "icon revalidated with 304 Not Modified; reusing local cached file"
                        );
                        let cached = CachedImage {
                            url_hash: local.record.url_hash,
                            source_url: local.record.source_url,
                            path: local.local_path,
                            width: local.record.width,
                            height: local.record.height,
                            size_bytes: local.record.size_bytes,
                            stale: false,
                            light_backdrop: local.record.light_backdrop,
                        };
                        return Ok((cached, Arc::new(local_bytes)));
                    }
                }

                // 极端竞态：服务端返回 304 但本地文件恰被删除，回退执行一次无条件下载。
                match self
                    .download_from_candidates(&candidates, None, cancel)
                    .await?
                {
                    CandidateDownloadOutcome::Downloaded { raw_bytes, etag } => (raw_bytes, etag),
                    CandidateDownloadOutcome::NotModified { .. } => {
                        return Err(ContentError::Cache {
                            detail: "unexpected 304 Not Modified on unconditional image request"
                                .to_owned(),
                        });
                    }
                }
            }
            CandidateDownloadOutcome::Downloaded { raw_bytes, etag } => (raw_bytes, etag),
        };

        if cancel.is_cancelled() {
            return Err(ContentError::Core(CoreError::Cancelled));
        }

        let images_dir = self.cache.images_dir().to_path_buf();
        let hash_owned = hash.to_owned();
        let (rel_path, final_path, width, height, icon_bytes, light_backdrop) =
            tokio::task::spawn_blocking(
                move || -> Result<(String, PathBuf, u32, u32, Vec<u8>, bool)> {
                    let (icon_bytes, width, height, ext, light_backdrop) =
                        transcode_icon_preserving_animation_with_backdrop(&raw_bytes)?;
                    let (rel_path, final_path) =
                        write_icon_atomically(&images_dir, &hash_owned, ext, &icon_bytes)?;
                    Ok((
                        rel_path,
                        final_path,
                        width,
                        height,
                        icon_bytes,
                        light_backdrop,
                    ))
                },
            )
            .await
            .map_err(|err| ContentError::Cache {
                detail: format!("image transcode worker failed: {err}"),
            })??;

        let size_bytes = icon_bytes.len() as u64;
        let now = unix_timestamp_secs();
        let record = ImageCacheRecord {
            url_hash: hash.to_owned(),
            source_url: source_url.to_owned(),
            rel_path,
            width,
            height,
            size_bytes,
            etag,
            fetched_at: now,
            last_accessed_at: now,
            light_backdrop: Some(light_backdrop),
        };
        self.cache.upsert_image_record(&record)?;

        let cached = CachedImage {
            url_hash: record.url_hash,
            source_url: record.source_url,
            path: final_path,
            width,
            height,
            size_bytes,
            stale: false,
            light_backdrop: Some(light_backdrop),
        };

        Ok((cached, Arc::new(icon_bytes)))
    }

    /// 按候选列表顺序拉取原始图片字节与可选 `ETag`（支持携带 `If-None-Match` 触发 304 复用）。
    async fn download_from_candidates(
        &self,
        candidates: &[String],
        if_none_match: Option<&str>,
        cancel: &CancellationToken,
    ) -> Result<CandidateDownloadOutcome> {
        let mut last_error: Option<String> = None;

        for candidate in candidates {
            if cancel.is_cancelled() {
                return Err(ContentError::Core(CoreError::Cancelled));
            }

            let req_fut = async {
                let mut req = self.http.get(candidate).timeout(self.request_timeout);
                if let Some(etag) = if_none_match {
                    req = req.header(reqwest::header::IF_NONE_MATCH, etag);
                }

                let resp = req
                    .send()
                    .await
                    .map_err(|err| format!("request error for {candidate}: {err}"))?;

                let status = resp.status();
                let etag = resp
                    .headers()
                    .get(reqwest::header::ETAG)
                    .and_then(|v| v.to_str().ok())
                    .map(str::to_owned);

                if status == StatusCode::NOT_MODIFIED && if_none_match.is_some() {
                    return Ok(CandidateDownloadOutcome::NotModified { etag });
                }

                if !status.is_success() {
                    return Err(format!("non-2xx status {status} for {candidate}"));
                }

                let bytes = resp
                    .bytes()
                    .await
                    .map_err(|err| format!("body read error for {candidate}: {err}"))?;
                if bytes.is_empty() {
                    return Err(format!("empty image response for {candidate}"));
                }

                Ok(CandidateDownloadOutcome::Downloaded {
                    raw_bytes: bytes.to_vec(),
                    etag,
                })
            };

            let outcome = tokio::select! {
                () = cancel.cancelled() => return Err(ContentError::Core(CoreError::Cancelled)),
                res = req_fut => res,
            };

            match outcome {
                Ok(ok) => return Ok(ok),
                Err(err) => {
                    warn!(url = %candidate, error = %err, "icon candidate download failed, trying next");
                    last_error = Some(err);
                }
            }
        }

        Err(ContentError::Cache {
            detail: last_error.unwrap_or_else(|| "no candidate urls available".to_owned()),
        })
    }
}

/// 单飞映射表 RAII 清理守卫。
struct InFlightGuard {
    map: Arc<Mutex<InFlightMap>>,
    key: String,
    active: bool,
}

impl InFlightGuard {
    fn take_sender(
        &mut self,
    ) -> Option<broadcast::Sender<std::result::Result<InFlightPayload, String>>> {
        if !self.active {
            return None;
        }
        self.active = false;
        self.map
            .lock()
            .ok()
            .and_then(|mut guard| guard.remove(&self.key))
    }
}

impl Drop for InFlightGuard {
    fn drop(&mut self) {
        if self.active {
            let _ = self.take_sender();
        }
    }
}

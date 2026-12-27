//! 远程图标缓存与 128x128 WebP/预算内动图转码管线（`ImageCache`）。
//!
//! 特性：
//! - 单飞去重（Singleflight）：同一 URL 并发请求合并为一次网络拉取与转码；
//! - 并发信号量限流（默认 4 并发）；
//! - 镜像候选 URL 顺序回退（通过 [`UrlCandidateResolver`] 注入）；
//! - `spawn_blocking` 中完成解码、等比缩放至 `<= 128x128`、动图抽帧规范化、底色判定与原子落盘；
//! - 存量超大旧缓存读盘自愈与 `light_backdrop` 惰性回填；
//! - 非破坏性刷新：拉取或转码失败时绝不删除已有旧缓存文件。

use std::collections::HashMap;
use std::fs;
use std::io;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use silex_core::CoreError;
use tokio::sync::{Semaphore, broadcast};
use tokio_util::sync::CancellationToken;
use tracing::{debug, warn};

pub use crate::cache::image_codec::{
    ANIMATED_ICON_MAX_DIMENSION, ANIMATED_ICON_MAX_FRAMES, ICON_MAX_DIMENSION,
    MAX_ANIMATED_DECODED_BYTES, MAX_REENCODED_ANIMATED_BYTES, icon_needs_light_backdrop,
    transcode_icon_preserving_animation, transcode_icon_to_webp_128,
    transcode_icon_to_webp_128_with_backdrop, url_hash,
};
use crate::cache::image_codec::{
    transcode_icon_preserving_animation_with_backdrop, write_icon_atomically,
};
use crate::cache::metadata::{CacheLookup, ImageCacheRecord, RemoteCache, is_fresh};
use crate::cache::schema::unix_timestamp_secs;
use crate::error::{ContentError, Result};

/// 图标缓存默认最大并发下载数。
pub const DEFAULT_IMAGE_CONCURRENCY: usize = 4;

/// 单个候选 URL 请求默认超时时长（10 秒）。
pub const DEFAULT_IMAGE_REQUEST_TIMEOUT: Duration = Duration::from_secs(10);

/// 图标缓存默认软过期时长（30 天）。
pub const DEFAULT_IMAGE_SOFT_TTL: Duration = Duration::from_secs(30 * 24 * 60 * 60);

/// 候选下载 URL 解析器（输入源 URL，返回按优先级排列的候选 URL 列表）。
pub type UrlCandidateResolver = Arc<dyn Fn(&str) -> Vec<String> + Send + Sync>;

/// 已落盘的本地缓存图标元数据。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CachedImage {
    /// 源 URL 的 SHA-256 十六进制小写摘要。
    pub url_hash: String,
    /// 原始图片 URL。
    pub source_url: String,
    /// 本地磁盘上的缓存文件绝对路径。
    pub path: PathBuf,
    /// 转码后的图片宽度（像素）。
    pub width: u32,
    /// 转码后的图片高度（像素）。
    pub height: u32,
    /// 落盘文件字节大小。
    pub size_bytes: u64,
    /// 是否已超过软过期阈值（`true` 表示当前为陈旧缓存，建议后台刷新）。
    pub stale: bool,
    /// 图标是否需要纯白底色衬托（持久化于 `remote_cache.db`）。
    pub light_backdrop: Option<bool>,
}

type InFlightPayload = (CachedImage, Arc<Vec<u8>>);
type InFlightMap = HashMap<String, broadcast::Sender<std::result::Result<InFlightPayload, String>>>;

/// 远程图标下载、转码与磁盘缓存管理器。
pub struct ImageCache {
    cache: Arc<RemoteCache>,
    http: reqwest::Client,
    url_resolver: UrlCandidateResolver,
    semaphore: Arc<Semaphore>,
    in_flight: Arc<Mutex<InFlightMap>>,
    request_timeout: Duration,
    soft_ttl: Duration,
}

impl ImageCache {
    /// 创建图标缓存管理器（默认 4 并发、10s 单次超时、30 天软过期）。
    pub fn new(
        cache: Arc<RemoteCache>,
        http: reqwest::Client,
        url_resolver: UrlCandidateResolver,
    ) -> Self {
        Self {
            cache,
            http,
            url_resolver,
            semaphore: Arc::new(Semaphore::new(DEFAULT_IMAGE_CONCURRENCY)),
            in_flight: Arc::new(Mutex::new(HashMap::new())),
            request_timeout: DEFAULT_IMAGE_REQUEST_TIMEOUT,
            soft_ttl: DEFAULT_IMAGE_SOFT_TTL,
        }
    }

    /// 返回默认的直连 URL 解析器（原样返回源 URL）。
    pub fn default_url_resolver() -> UrlCandidateResolver {
        Arc::new(|url: &str| vec![url.to_owned()])
    }

    /// 自定义最大并发下载数（最小为 1）。
    pub fn with_concurrency(mut self, permits: usize) -> Self {
        self.semaphore = Arc::new(Semaphore::new(permits.max(1)));
        self
    }

    /// 自定义单个候选 URL 请求超时时长。
    pub fn with_request_timeout(mut self, timeout: Duration) -> Self {
        self.request_timeout = timeout;
        self
    }

    /// 自定义图标软过期时长。
    pub fn with_soft_ttl(mut self, soft_ttl: Duration) -> Self {
        self.soft_ttl = soft_ttl;
        self
    }

    /// 查询本地已缓存的图标元数据，同时校验磁盘文件存在性、执行存量超尺寸自愈与 `light_backdrop` 惰性回填。
    ///
    /// 若数据库中存在记录但磁盘文件已缺失，会自动清理陈旧索引行并返回 [`CacheLookup::Miss`]。
    pub fn get_cached_image(&self, source_url: &str) -> Result<CacheLookup<CachedImage>> {
        match self.lookup_cached_image(source_url, false)? {
            CacheLookup::Fresh((cached, _)) => Ok(CacheLookup::Fresh(cached)),
            CacheLookup::Stale((cached, _)) => Ok(CacheLookup::Stale(cached)),
            CacheLookup::Miss => Ok(CacheLookup::Miss),
        }
    }

    /// 查询本地已缓存的图标元数据及其磁盘字节（单次读盘；当 `light_backdrop` 已持久化且尺寸合规时完全零解码）。
    pub fn get_cached_image_with_bytes(
        &self,
        source_url: &str,
    ) -> Result<CacheLookup<(CachedImage, Vec<u8>)>> {
        match self.lookup_cached_image(source_url, true)? {
            CacheLookup::Fresh((cached, Some(bytes))) => Ok(CacheLookup::Fresh((cached, bytes))),
            CacheLookup::Stale((cached, Some(bytes))) => Ok(CacheLookup::Stale((cached, bytes))),
            _ => Ok(CacheLookup::Miss),
        }
    }

    /// 内部统一读盘查询：支持存量超大图标（`> ICON_MAX_DIMENSION`）自愈重转码与 v1 记录 `light_backdrop` 惰性回填。
    fn lookup_cached_image(
        &self,
        source_url: &str,
        include_bytes: bool,
    ) -> Result<CacheLookup<(CachedImage, Option<Vec<u8>>)>> {
        let hash = url_hash(source_url);
        let Some(mut record) = self.cache.get_image_record(&hash)? else {
            return Ok(CacheLookup::Miss);
        };

        let mut abs_path = self.cache.images_dir().join(&record.rel_path);
        if !abs_path.is_file() {
            debug!(
                url_hash = %hash,
                path = %abs_path.display(),
                "cached image file missing on disk, pruning stale db row"
            );
            let _ = self.cache.delete_image_record(&hash)?;
            return Ok(CacheLookup::Miss);
        }

        let now = unix_timestamp_secs();
        let needs_self_heal =
            record.width > ICON_MAX_DIMENSION || record.height > ICON_MAX_DIMENSION;
        let needs_backdrop_backfill = record.light_backdrop.is_none();

        let mut loaded_bytes: Option<Vec<u8>> = None;

        if needs_self_heal {
            let raw = match fs::read(&abs_path) {
                Ok(b) if !b.is_empty() => b,
                _ => {
                    let _ = self.cache.delete_image_record(&hash)?;
                    return Ok(CacheLookup::Miss);
                }
            };

            match transcode_icon_preserving_animation_with_backdrop(&raw) {
                Ok((new_bytes, new_w, new_h, new_ext, light)) => {
                    let (new_rel_path, new_final_path) =
                        write_icon_atomically(self.cache.images_dir(), &hash, new_ext, &new_bytes)?;
                    let old_rel = record.rel_path.clone();
                    let old_abs = abs_path;

                    record.rel_path = new_rel_path;
                    record.width = new_w;
                    record.height = new_h;
                    record.size_bytes = new_bytes.len() as u64;
                    record.last_accessed_at = now;
                    record.light_backdrop = Some(light);
                    self.cache.upsert_image_record(&record)?;

                    if record.rel_path != old_rel {
                        match fs::remove_file(&old_abs) {
                            Ok(()) => {}
                            Err(err) if err.kind() == io::ErrorKind::NotFound => {}
                            Err(err) => {
                                warn!(
                                    path = %old_abs.display(),
                                    error = %err,
                                    "failed to remove old oversized cached image file after self-heal"
                                );
                            }
                        }
                    }

                    abs_path = new_final_path;
                    if include_bytes {
                        loaded_bytes = Some(new_bytes);
                    }
                }
                Err(err) => {
                    warn!(
                        url_hash = %hash,
                        error = %err,
                        "failed to self-heal oversized cached image, pruning stale entry"
                    );
                    let _ = self.cache.delete_image_record(&hash)?;
                    let _ = fs::remove_file(&abs_path);
                    return Ok(CacheLookup::Miss);
                }
            }
        } else if needs_backdrop_backfill {
            let bytes = match fs::read(&abs_path) {
                Ok(b) if !b.is_empty() => b,
                _ => {
                    let _ = self.cache.delete_image_record(&hash)?;
                    return Ok(CacheLookup::Miss);
                }
            };
            let light = icon_needs_light_backdrop(&bytes);
            self.cache.update_image_light_backdrop(&hash, light)?;
            self.cache.touch_image_accessed(&hash, now)?;
            record.light_backdrop = Some(light);
            if include_bytes {
                loaded_bytes = Some(bytes);
            }
        } else {
            if include_bytes {
                let bytes = match fs::read(&abs_path) {
                    Ok(b) if !b.is_empty() => b,
                    _ => {
                        let _ = self.cache.delete_image_record(&hash)?;
                        return Ok(CacheLookup::Miss);
                    }
                };
                loaded_bytes = Some(bytes);
            }
            self.cache.touch_image_accessed(&hash, now)?;
        }

        let fresh = is_fresh(record.fetched_at, now, self.soft_ttl);
        let cached = CachedImage {
            url_hash: record.url_hash,
            source_url: record.source_url,
            path: abs_path,
            width: record.width,
            height: record.height,
            size_bytes: record.size_bytes,
            stale: !fresh,
            light_backdrop: record.light_backdrop,
        };

        if fresh {
            Ok(CacheLookup::Fresh((cached, loaded_bytes)))
        } else {
            Ok(CacheLookup::Stale((cached, loaded_bytes)))
        }
    }

    /// 拉取远程图标、规范化转码并原子写入磁盘与索引库。
    ///
    /// - 同一 `source_url` 并发调用自动执行单飞去重；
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

    /// 单飞 Leader 执行逻辑：限流 -> 候选 URL 下载 -> 阻塞池转码落盘 -> 更新数据库索引。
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

        let (raw_bytes, etag) = self.download_from_candidates(&candidates, cancel).await?;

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

    /// 按候选列表顺序拉取原始图片字节与可选 `ETag`。
    async fn download_from_candidates(
        &self,
        candidates: &[String],
        cancel: &CancellationToken,
    ) -> Result<(Vec<u8>, Option<String>)> {
        let mut last_error: Option<String> = None;

        for candidate in candidates {
            if cancel.is_cancelled() {
                return Err(ContentError::Core(CoreError::Cancelled));
            }

            let req_fut = async {
                let resp = self
                    .http
                    .get(candidate)
                    .timeout(self.request_timeout)
                    .send()
                    .await
                    .map_err(|err| format!("request error for {candidate}: {err}"))?;

                let status = resp.status();
                if !status.is_success() {
                    return Err(format!("non-2xx status {status} for {candidate}"));
                }

                let etag = resp
                    .headers()
                    .get(reqwest::header::ETAG)
                    .and_then(|v| v.to_str().ok())
                    .map(str::to_owned);

                let bytes = resp
                    .bytes()
                    .await
                    .map_err(|err| format!("body read error for {candidate}: {err}"))?;
                if bytes.is_empty() {
                    return Err(format!("empty image response for {candidate}"));
                }

                Ok((bytes.to_vec(), etag))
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

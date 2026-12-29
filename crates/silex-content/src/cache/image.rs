//! 远程图标缓存与 128x128 WebP/预算内动图转码管线（`ImageCache`）。
//!
//! 特性：
//! - 单飞去重（Singleflight）：同一 URL 并发请求合并为一次网络拉取与转码；
//! - 条件请求 304 闭环：本地已缓存且具 `ETag` 时附加 `If-None-Match`，命中 `304 Not Modified` 零重下、零转码、零覆写；
//! - 并发信号量限流（默认 4 并发）；
//! - 镜像候选 URL 顺序回退（通过 [`UrlCandidateResolver`] 注入）；
//! - `spawn_blocking` 中完成解码、等比缩放至 `<= 128x128`、动图抽帧规范化、底色判定与原子落盘；
//! - 存量超大旧缓存读盘自愈与 `light_backdrop` 惰性回填；
//! - 非破坏性刷新：拉取或转码失败时绝不删除已有旧缓存文件。

mod animated;
mod codec;
mod fetch;
mod revalidation;

use std::collections::HashMap;
use std::fs;
use std::io;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use tokio::sync::{Semaphore, broadcast};
use tracing::{debug, warn};

use crate::cache::remote::RemoteCache;
use crate::cache::storage::schema::unix_timestamp_secs;
use crate::cache::types::{CacheLookup, is_fresh};
use crate::error::Result;
pub(crate) use animated::transcode_icon_preserving_animation_with_budget;
pub use animated::{
    transcode_icon_preserving_animation, transcode_icon_preserving_animation_with_backdrop,
};
use codec::write_icon_atomically;
pub use codec::{
    ANIMATED_ICON_MAX_DIMENSION, ANIMATED_ICON_MAX_FRAMES, ICON_MAX_DIMENSION,
    MAX_ANIMATED_DECODED_BYTES, MAX_REENCODED_ANIMATED_BYTES, icon_needs_light_backdrop,
    transcode_icon_to_webp_128, transcode_icon_to_webp_128_with_backdrop, url_hash,
};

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

pub(super) type InFlightPayload = (CachedImage, Arc<Vec<u8>>);
pub(super) type InFlightMap =
    HashMap<String, broadcast::Sender<std::result::Result<InFlightPayload, String>>>;

/// 远程图标下载、转码与磁盘缓存管理器。
pub struct ImageCache {
    pub(super) cache: Arc<RemoteCache>,
    pub(super) http: reqwest::Client,
    pub(super) url_resolver: UrlCandidateResolver,
    pub(super) semaphore: Arc<Semaphore>,
    pub(super) in_flight: Arc<Mutex<InFlightMap>>,
    pub(super) request_timeout: Duration,
    pub(super) soft_ttl: Duration,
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
}

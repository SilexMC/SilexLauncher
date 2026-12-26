//! 远程图标缓存与 128x128 WebP 转码管线（`ImageCache`）。
//!
//! 特性：
//! - 单飞去重（Singleflight）：同一 URL 并发请求合并为一次网络拉取与转码；
//! - 并发信号量限流（默认 6 并发）；
//! - 镜像候选 URL 顺序回退（通过 [`UrlCandidateResolver`] 注入）；
//! - `spawn_blocking` 中完成解码、等比缩放至 `<= 128x128`、WebP 编码与原子落盘；
//! - 非破坏性刷新：拉取或转码失败时绝不删除已有旧缓存文件。

use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{Cursor, Write as _};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use image::{GenericImageView as _, ImageFormat};
use sha2::{Digest as _, Sha256};
use silex_core::CoreError;
use tokio::sync::{Semaphore, broadcast};
use tokio_util::sync::CancellationToken;
use tracing::{debug, warn};

use crate::cache::metadata::{CacheLookup, ImageCacheRecord, RemoteCache, is_fresh};
use crate::cache::schema::unix_timestamp_secs;
use crate::error::{ContentError, Result};

/// 图标缓存默认最大并发下载数。
pub const DEFAULT_IMAGE_CONCURRENCY: usize = 6;

/// 单个候选 URL 请求默认超时时长（10 秒）。
pub const DEFAULT_IMAGE_REQUEST_TIMEOUT: Duration = Duration::from_secs(10);

/// 图标缓存默认软过期时长（30 天）。
pub const DEFAULT_IMAGE_SOFT_TTL: Duration = Duration::from_secs(30 * 24 * 60 * 60);

/// 图标转码后的最大边长（像素）。
pub const ICON_MAX_DIMENSION: u32 = 128;

/// 原子写临时文件自增序号，避免同进程并发写冲突。
static TEMP_FILE_NONCE: AtomicU64 = AtomicU64::new(1);

/// 候选下载 URL 解析器（输入源 URL，返回按优先级排列的候选 URL 列表）。
pub type UrlCandidateResolver = Arc<dyn Fn(&str) -> Vec<String> + Send + Sync>;

/// 已落盘的本地缓存图标元数据。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CachedImage {
    /// 源 URL 的 SHA-256 十六进制小写摘要。
    pub url_hash: String,
    /// 原始图片 URL。
    pub source_url: String,
    /// 本地磁盘上的 WebP 绝对路径。
    pub path: PathBuf,
    /// 转码后的图片宽度（像素）。
    pub width: u32,
    /// 转码后的图片高度（像素）。
    pub height: u32,
    /// 落盘 WebP 文件字节大小。
    pub size_bytes: u64,
    /// 是否已超过软过期阈值（`true` 表示当前为陈旧缓存，建议后台刷新）。
    pub stale: bool,
}

type InFlightMap = HashMap<String, broadcast::Sender<std::result::Result<CachedImage, String>>>;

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
    /// 创建图标缓存管理器（默认 6 并发、10s 单次超时、30 天软过期）。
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

    /// 查询本地已缓存的图标，同时校验磁盘文件存在性。
    ///
    /// 若数据库中存在记录但磁盘文件已缺失，会自动清理陈旧索引行并返回 [`CacheLookup::Miss`]。
    pub fn get_cached_image(&self, source_url: &str) -> Result<CacheLookup<CachedImage>> {
        let hash = url_hash(source_url);
        let Some(record) = self.cache.get_image_record(&hash)? else {
            return Ok(CacheLookup::Miss);
        };

        let abs_path = self.cache.images_dir().join(&record.rel_path);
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
        self.cache.touch_image_accessed(&hash, now)?;
        let fresh = is_fresh(record.fetched_at, now, self.soft_ttl);
        let cached = CachedImage {
            url_hash: record.url_hash,
            source_url: record.source_url,
            path: abs_path,
            width: record.width,
            height: record.height,
            size_bytes: record.size_bytes,
            stale: !fresh,
        };

        if fresh {
            Ok(CacheLookup::Fresh(cached))
        } else {
            Ok(CacheLookup::Stale(cached))
        }
    }

    /// 拉取远程图标、转码为 `<= 128x128` WebP 并原子写入磁盘与索引库。
    ///
    /// - 同一 `source_url` 并发调用自动执行单飞去重；
    /// - 拉取或转码失败时绝不删除磁盘上已有的旧缓存文件。
    pub async fn fetch_and_cache(
        &self,
        source_url: &str,
        cancel: CancellationToken,
    ) -> Result<CachedImage> {
        if cancel.is_cancelled() {
            return Err(ContentError::Core(CoreError::Cancelled));
        }

        let hash = url_hash(source_url);

        // 单飞去重：若已有同 URL 正在拉取，直接订阅其广播结果
        let existing_rx = {
            let mut guard = self.in_flight.lock().map_err(|_| ContentError::DatabaseLock)?;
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
                    Ok(Ok(img)) => Ok(img),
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

        let result = self.fetch_and_cache_leader(source_url, &hash, &cancel).await;

        // 先从 in_flight 移除再广播，确保后续新请求不会订阅到已完成通道
        let tx = guard.take_sender();
        if let Some(tx) = tx {
            let payload = match &result {
                Ok(img) => Ok(img.clone()),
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
    ) -> Result<CachedImage> {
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
        let (rel_path, final_path, width, height, size_bytes) =
            tokio::task::spawn_blocking(move || -> Result<(String, PathBuf, u32, u32, u64)> {
                let (webp_bytes, width, height) = transcode_icon_to_webp_128(&raw_bytes)?;
                let prefix = &hash_owned[..2];
                let rel_path = format!("{prefix}/{hash_owned}.webp");
                let subdir = images_dir.join(prefix);
                fs::create_dir_all(&subdir).map_err(|source| ContentError::Io {
                    path: subdir.clone(),
                    source,
                })?;

                let final_path = subdir.join(format!("{hash_owned}.webp"));
                let nonce = TEMP_FILE_NONCE.fetch_add(1, Ordering::Relaxed);
                let tmp_path =
                    subdir.join(format!("{hash_owned}.webp.tmp.{}.{nonce}", std::process::id()));

                let write_res = (|| -> std::io::Result<()> {
                    let mut file = File::create(&tmp_path)?;
                    file.write_all(&webp_bytes)?;
                    file.flush()?;
                    Ok(())
                })();

                if let Err(source) = write_res {
                    let _ = fs::remove_file(&tmp_path);
                    return Err(ContentError::Io {
                        path: tmp_path,
                        source,
                    });
                }

                if let Err(source) = fs::rename(&tmp_path, &final_path) {
                    let _ = fs::remove_file(&tmp_path);
                    return Err(ContentError::Io {
                        path: final_path,
                        source,
                    });
                }

                Ok((rel_path, final_path, width, height, webp_bytes.len() as u64))
            })
            .await
            .map_err(|err| ContentError::Cache {
                detail: format!("image transcode worker failed: {err}"),
            })??;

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
        };
        self.cache.upsert_image_record(&record)?;

        Ok(CachedImage {
            url_hash: record.url_hash,
            source_url: record.source_url,
            path: final_path,
            width,
            height,
            size_bytes,
            stale: false,
        })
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
    ) -> Option<broadcast::Sender<std::result::Result<CachedImage, String>>> {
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

/// 计算源 URL 的 SHA-256 十六进制小写摘要（用作 `image_cache.url_hash` 及磁盘文件名）。
pub fn url_hash(source_url: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(source_url.as_bytes());
    let digest = hasher.finalize();
    let mut out = String::with_capacity(64);
    for byte in digest {
        use std::fmt::Write as _;
        let _ = write!(out, "{byte:02x}");
    }
    out
}

/// 将任意受支持格式（PNG / JPEG / WebP / GIF 首帧）的图片字节解码、等比缩放至 `<= 128x128` 并编码为 WebP。
///
/// 返回 `(webp_bytes, width, height)`。
pub fn transcode_icon_to_webp_128(raw_bytes: &[u8]) -> Result<(Vec<u8>, u32, u32)> {
    if raw_bytes.is_empty() {
        return Err(ContentError::Cache {
            detail: "empty image payload".to_owned(),
        });
    }

    let img = image::load_from_memory(raw_bytes).map_err(|err| ContentError::Cache {
        detail: format!("failed to decode image: {err}"),
    })?;

    let (w, h) = img.dimensions();
    let resized = if w > ICON_MAX_DIMENSION || h > ICON_MAX_DIMENSION {
        img.thumbnail(ICON_MAX_DIMENSION, ICON_MAX_DIMENSION)
    } else {
        img
    };

    let (out_w, out_h) = resized.dimensions();
    let mut out_bytes = Vec::new();
    resized
        .write_to(&mut Cursor::new(&mut out_bytes), ImageFormat::WebP)
        .map_err(|err| ContentError::Cache {
            detail: format!("failed to encode webp icon: {err}"),
        })?;

    Ok((out_bytes, out_w, out_h))
}

/// 检测图标字节是否具有明显透明背景（用于决定是否在 UI 图标容器内垫纯白底色）。
///
/// 仅采样四条边中间 50% 区域（避开圆角矩形或圆形图标的四角透明区），
/// 避免给本身不透明的方形/圆角方形图标误加白底与白边。
pub fn icon_needs_light_backdrop(bytes: &[u8]) -> bool {
    let Ok(img) = image::load_from_memory(bytes) else {
        return false;
    };
    if !img.color().has_alpha() {
        return false;
    }

    let rgba = img.to_rgba8();
    let (w, h) = rgba.dimensions();
    if w == 0 || h == 0 {
        return false;
    }

    let mut transparent = 0usize;
    let mut total = 0usize;

    let x_start = w / 4;
    let x_end = (w * 3) / 4;
    let y_start = h / 4;
    let y_end = (h * 3) / 4;
    let depth = (w.min(h) / 16).clamp(1, 3);

    for x in x_start..x_end {
        for d in 0..depth {
            if rgba.get_pixel(x, d)[3] < 200 {
                transparent += 1;
            }
            if rgba.get_pixel(x, h - 1 - d)[3] < 200 {
                transparent += 1;
            }
            total += 2;
        }
    }

    for y in y_start..y_end {
        for d in 0..depth {
            if rgba.get_pixel(d, y)[3] < 200 {
                transparent += 1;
            }
            if rgba.get_pixel(w - 1 - d, y)[3] < 200 {
                transparent += 1;
            }
            total += 2;
        }
    }

    total > 0 && (transparent as f32 / total as f32) > 0.15
}

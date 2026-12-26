//! Modrinth 社区图标 L1 内存 LRU 缓存与异步预取管线（对接 `ImageCache` 128x128 WebP 磁盘缓存）。

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use gpui_kit::{App, AsyncApp, Entity, Image, ImageFormat};
use silex_content::cache::{CacheLookup, ImageCache, icon_needs_light_backdrop};
use tokio_util::sync::CancellationToken;

use crate::runtime::TokioRuntime;
use crate::state::AppState;
use crate::state::downloads::community::CommunityStoreState;

/// 已解码的社区/资源图标句柄及是否需要纯白底色衬托。
#[derive(Clone)]
pub(crate) struct CachedIcon {
    pub(crate) image: Arc<Image>,
    pub(crate) light_backdrop: bool,
}

impl CachedIcon {
    pub(crate) fn new(image: Arc<Image>, light_backdrop: bool) -> Self {
        Self {
            image,
            light_backdrop,
        }
    }
}

/// L1 内存图标 LRU 缓存默认容量上限（条目数）。
pub(crate) const ICON_LRU_CAPACITY: usize = 384;

/// 图标拉取失败后的退避冷却时长（避免不可达图标在界面重绘时循环重试）。
pub(crate) const ICON_FAILURE_BACKOFF: Duration = Duration::from_secs(30);

struct LruEntry {
    icon: CachedIcon,
    last_used: AtomicU64,
}

/// 绑定容量上限的 L1 内存图标 LRU 缓存（支持在只读视图渲染期间无锁更新访问序号）。
pub(crate) struct IconLruCache {
    capacity: usize,
    clock: AtomicU64,
    entries: HashMap<String, LruEntry>,
}

impl IconLruCache {
    /// 构造指定容量上限的 L1 图标 LRU 缓存（容量最小钳制为 1）。
    pub(crate) fn new(capacity: usize) -> Self {
        Self {
            capacity: capacity.max(1),
            clock: AtomicU64::new(1),
            entries: HashMap::new(),
        }
    }

    fn next_tick(&self) -> u64 {
        self.clock.fetch_add(1, Ordering::Relaxed)
    }

    /// 读取已缓存的图标句柄并刷新其最近使用序号。
    pub(crate) fn get(&self, url: &str) -> Option<CachedIcon> {
        let entry = self.entries.get(url)?;
        entry.last_used.store(self.next_tick(), Ordering::Relaxed);
        Some(entry.icon.clone())
    }

    /// 检查指定 URL 是否已在 L1 缓存中。
    pub(crate) fn contains(&self, url: &str) -> bool {
        self.entries.contains_key(url)
    }

    /// 写入或刷新图标缓存条目；达到容量上限时淘汰最久未使用的条目。
    pub(crate) fn insert(&mut self, url: String, icon: CachedIcon) {
        let tick = self.next_tick();
        if let Some(existing) = self.entries.get_mut(&url) {
            existing.icon = icon;
            existing.last_used.store(tick, Ordering::Relaxed);
            return;
        }

        if self.entries.len() >= self.capacity
            && let Some(evict_key) = self
                .entries
                .iter()
                .min_by_key(|(_, entry)| entry.last_used.load(Ordering::Relaxed))
                .map(|(k, _)| k.clone())
        {
            self.entries.remove(&evict_key);
        }

        self.entries.insert(
            url,
            LruEntry {
                icon,
                last_used: AtomicU64::new(tick),
            },
        );
    }

    /// 清空全部 L1 缓存条目。
    pub(crate) fn clear(&mut self) {
        self.entries.clear();
    }

    /// 返回当前已缓存的条目数。
    #[cfg(test)]
    pub(crate) fn len(&self) -> usize {
        self.entries.len()
    }
}

fn is_http_icon_url(url: &str) -> bool {
    url.starts_with("http://") || url.starts_with("https://")
}

enum DiskIconLookup {
    Fresh(Vec<u8>, bool),
    Stale(Vec<u8>, bool),
    Miss,
}

enum FetchOutcome {
    Loaded(Vec<u8>, bool),
    Cancelled,
    Failed(String),
}

fn read_disk_cached_icon(image_cache: &ImageCache, url: &str) -> DiskIconLookup {
    match image_cache.get_cached_image(url) {
        Ok(CacheLookup::Fresh(cached)) => match std::fs::read(&cached.path) {
            Ok(bytes) if !bytes.is_empty() => {
                let light = icon_needs_light_backdrop(&bytes);
                DiskIconLookup::Fresh(bytes, light)
            }
            _ => DiskIconLookup::Miss,
        },
        Ok(CacheLookup::Stale(cached)) => match std::fs::read(&cached.path) {
            Ok(bytes) if !bytes.is_empty() => {
                let light = icon_needs_light_backdrop(&bytes);
                DiskIconLookup::Stale(bytes, light)
            }
            _ => DiskIconLookup::Miss,
        },
        Ok(CacheLookup::Miss) | Err(_) => DiskIconLookup::Miss,
    }
}

fn clear_in_flight(community: &Entity<CommunityStoreState>, epoch: u64, url: &str, cx: &mut App) {
    community.update(cx, |s, _cx| {
        if s.icon_cache_epoch == epoch {
            s.icon_in_flight.remove(url);
        }
    });
}

/// 批量预取社区项目图标至 L1 LRU 缓存（自动去重、退避过滤与 SWR 陈旧图无感刷新）。
pub(crate) fn prefetch_icons(urls: Vec<String>, cancel: CancellationToken, cx: &mut App) {
    if urls.is_empty() || cancel.is_cancelled() {
        return;
    }

    let (image_cache, community) = {
        let app = cx.global::<AppState>();
        (app.image_cache(), app.community.clone())
    };
    let Some(image_cache) = image_cache else {
        return;
    };

    let (pending, epoch) = community.update(cx, |s, _cx| {
        let now = Instant::now();
        s.icon_failed_until.retain(|_, until| *until > now);

        let mut accepted = Vec::new();
        for raw in urls {
            let trimmed = raw.trim();
            if !is_http_icon_url(trimmed) {
                continue;
            }
            if s.icon_lru.contains(trimmed)
                || s.icon_in_flight.contains(trimmed)
                || s.icon_failed_until.contains_key(trimmed)
            {
                continue;
            }
            let normalized = trimmed.to_owned();
            s.icon_in_flight.insert(normalized.clone());
            accepted.push(normalized);
        }
        (accepted, s.icon_cache_epoch)
    });

    for url in pending {
        load_single_icon(
            url,
            Arc::clone(&image_cache),
            community.clone(),
            epoch,
            cancel.clone(),
            cx,
        );
    }
}

fn load_single_icon(
    url: String,
    image_cache: Arc<ImageCache>,
    community: Entity<CommunityStoreState>,
    epoch: u64,
    cancel: CancellationToken,
    cx: &mut App,
) {
    let cache_for_disk = Arc::clone(&image_cache);
    let url_for_disk = url.clone();
    let Some(disk_task) = TokioRuntime::spawn(cx, async move {
        tokio::task::spawn_blocking(move || read_disk_cached_icon(&cache_for_disk, &url_for_disk))
            .await
    }) else {
        clear_in_flight(&community, epoch, &url, cx);
        return;
    };

    cx.spawn(async move |cx: &mut AsyncApp| {
        let disk_outcome = disk_task.await;
        cx.update(|cx| match disk_outcome {
            Ok(Ok(DiskIconLookup::Fresh(bytes, light_backdrop))) => {
                let icon = CachedIcon::new(
                    Arc::new(Image::from_bytes(ImageFormat::Webp, bytes)),
                    light_backdrop,
                );
                community.update(cx, |s, cx| {
                    if s.icon_cache_epoch != epoch {
                        return;
                    }
                    s.icon_in_flight.remove(&url);
                    s.icon_failed_until.remove(&url);
                    s.icon_lru.insert(url, icon);
                    cx.notify();
                });
            }
            Ok(Ok(DiskIconLookup::Stale(old_bytes, light_backdrop))) => {
                let old_icon = CachedIcon::new(
                    Arc::new(Image::from_bytes(ImageFormat::Webp, old_bytes)),
                    light_backdrop,
                );
                let still_valid = community.update(cx, |s, cx| {
                    if s.icon_cache_epoch != epoch {
                        return false;
                    }
                    s.icon_failed_until.remove(&url);
                    s.icon_lru.insert(url.clone(), old_icon);
                    cx.notify();
                    true
                });
                if still_valid && !cancel.is_cancelled() {
                    spawn_network_icon_fetch(
                        url,
                        image_cache,
                        community,
                        epoch,
                        cancel,
                        true,
                        cx,
                    );
                } else {
                    clear_in_flight(&community, epoch, &url, cx);
                }
            }
            Ok(Ok(DiskIconLookup::Miss)) | Ok(Err(_)) | Err(_) => {
                if cancel.is_cancelled() {
                    clear_in_flight(&community, epoch, &url, cx);
                } else {
                    spawn_network_icon_fetch(
                        url,
                        image_cache,
                        community,
                        epoch,
                        cancel,
                        false,
                        cx,
                    );
                }
            }
        });
    })
    .detach();
}

fn spawn_network_icon_fetch(
    url: String,
    image_cache: Arc<ImageCache>,
    community: Entity<CommunityStoreState>,
    epoch: u64,
    cancel: CancellationToken,
    is_stale_revalidate: bool,
    cx: &mut App,
) {
    let url_for_fetch = url.clone();
    let Some(fetch_task) = TokioRuntime::spawn(cx, async move {
        match image_cache.fetch_and_cache(&url_for_fetch, cancel).await {
            Ok(cached) => {
                let path = cached.path;
                match tokio::task::spawn_blocking(move || {
                    std::fs::read(&path).map(|bytes| {
                        let light = !bytes.is_empty() && icon_needs_light_backdrop(&bytes);
                        (bytes, light)
                    })
                })
                .await
                {
                    Ok(Ok((bytes, light))) if !bytes.is_empty() => {
                        FetchOutcome::Loaded(bytes, light)
                    }
                    Ok(Ok(_)) => FetchOutcome::Failed("cached webp file is empty".to_owned()),
                    Ok(Err(err)) => FetchOutcome::Failed(err.to_string()),
                    Err(err) => FetchOutcome::Failed(err.to_string()),
                }
            }
            Err(err) if err.is_cancelled() => FetchOutcome::Cancelled,
            Err(err) => FetchOutcome::Failed(err.to_string()),
        }
    }) else {
        clear_in_flight(&community, epoch, &url, cx);
        return;
    };

    cx.spawn(async move |cx: &mut AsyncApp| {
        let outcome = fetch_task.await;
        cx.update(|cx| {
            community.update(cx, |s, cx| {
                if s.icon_cache_epoch != epoch {
                    return;
                }
                s.icon_in_flight.remove(&url);
                match outcome {
                    Ok(FetchOutcome::Loaded(bytes, light_backdrop)) => {
                        let icon = CachedIcon::new(
                            Arc::new(Image::from_bytes(ImageFormat::Webp, bytes)),
                            light_backdrop,
                        );
                        s.icon_failed_until.remove(&url);
                        s.icon_lru.insert(url, icon);
                        cx.notify();
                    }
                    Ok(FetchOutcome::Cancelled) => {}
                    Ok(FetchOutcome::Failed(detail)) => {
                        if is_stale_revalidate {
                            tracing::debug!(
                                url = %url,
                                %detail,
                                "stale icon revalidation failed, keeping cached L1 icon"
                            );
                        } else {
                            tracing::debug!(
                                url = %url,
                                %detail,
                                "icon fetch failed, entering failure backoff"
                            );
                            s.icon_failed_until
                                .insert(url, Instant::now() + ICON_FAILURE_BACKOFF);
                        }
                    }
                    Err(err) => {
                        if !is_stale_revalidate {
                            tracing::debug!(
                                url = %url,
                                %err,
                                "icon fetch task failed, entering failure backoff"
                            );
                            s.icon_failed_until
                                .insert(url, Instant::now() + ICON_FAILURE_BACKOFF);
                        }
                    }
                }
            });
        });
    })
    .detach();
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dummy_image(seed: u8) -> CachedIcon {
        CachedIcon::new(
            Arc::new(Image::from_bytes(ImageFormat::Webp, vec![seed; 8])),
            false,
        )
    }

    #[test]
    fn lru_evicts_least_recently_used_entry() {
        let mut cache = IconLruCache::new(2);
        cache.insert("https://a.test/1.png".to_owned(), dummy_image(1));
        cache.insert("https://a.test/2.png".to_owned(), dummy_image(2));

        // Touch entry 1 so entry 2 becomes least recently used.
        assert!(cache.get("https://a.test/1.png").is_some());

        cache.insert("https://a.test/3.png".to_owned(), dummy_image(3));
        assert_eq!(cache.len(), 2);
        assert!(cache.contains("https://a.test/1.png"));
        assert!(!cache.contains("https://a.test/2.png"));
        assert!(cache.contains("https://a.test/3.png"));
    }

    #[test]
    fn lru_clear_empties_entries() {
        let mut cache = IconLruCache::new(4);
        cache.insert("https://a.test/1.png".to_owned(), dummy_image(1));
        assert_eq!(cache.len(), 1);
        cache.clear();
        assert_eq!(cache.len(), 0);
        assert!(cache.get("https://a.test/1.png").is_none());
    }
}

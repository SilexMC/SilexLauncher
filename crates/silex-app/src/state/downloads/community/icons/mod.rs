//! Modrinth 社区图标 L1 内存 LRU 缓存、GPUI 资产引用计数管理与批量异步预取管线。

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use gpui_kit::{App, AsyncApp, Entity, Image, ImageFormat};
use silex_content::cache::{CacheLookup, DEFAULT_IMAGE_CONCURRENCY, ImageCache};
use tokio::sync::mpsc;
use tokio::task::JoinSet;
use tokio_util::sync::CancellationToken;

use crate::infra::runtime::TokioRuntime;
use crate::state::AppState;
use crate::state::downloads::community::CommunityStoreState;

#[cfg(test)]
#[path = "../../../../../tests/unit/community/icons.rs"]
mod tests;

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
pub(crate) const ICON_LRU_CAPACITY: usize = 128;

/// 图标拉取失败后的退避冷却时长（避免不可达图标在界面重绘时循环重试）。
pub(crate) const ICON_FAILURE_BACKOFF: Duration = Duration::from_secs(30);

/// 磁盘批量读盘与网络拉取结果通道容量。
const ICON_BATCH_CHANNEL_CAPACITY: usize = 32;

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

    /// 写入或刷新图标缓存条目；若替换同键旧值或满容淘汰最久未使用条目，返回被移出的旧条目。
    pub(crate) fn insert(&mut self, url: String, icon: CachedIcon) -> Option<CachedIcon> {
        let tick = self.next_tick();
        if let Some(existing) = self.entries.get_mut(&url) {
            let replaced = std::mem::replace(&mut existing.icon, icon);
            existing.last_used.store(tick, Ordering::Relaxed);
            return Some(replaced);
        }

        let evicted = if self.entries.len() >= self.capacity {
            self.entries
                .iter()
                .min_by_key(|(_, entry)| entry.last_used.load(Ordering::Relaxed))
                .map(|(k, _)| k.clone())
                .and_then(|evict_key| self.entries.remove(&evict_key))
                .map(|entry| entry.icon)
        } else {
            None
        };

        self.entries.insert(
            url,
            LruEntry {
                icon,
                last_used: AtomicU64::new(tick),
            },
        );
        evicted
    }

    /// 写入或刷新图标缓存条目并精确维护 GPUI 图片资产引用计数（先 claim 新图，再 release 旧图）。
    pub(crate) fn insert_with_cx(&mut self, url: String, icon: CachedIcon, cx: &mut App) {
        icon.image.claim_asset(cx);
        if let Some(removed) = self.insert(url, icon) {
            removed.image.release_asset(cx);
        }
    }

    /// 清空全部 L1 缓存条目并返回被移除的条目列表。
    pub(crate) fn clear(&mut self) -> Vec<CachedIcon> {
        self.entries.drain().map(|(_, entry)| entry.icon).collect()
    }

    /// 清空全部 L1 缓存条目并释放所有已登记的 GPUI 图片资产引用。
    pub(crate) fn clear_with_cx(&mut self, cx: &mut App) {
        for removed in self.clear() {
            removed.image.release_asset(cx);
        }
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

fn detect_image_format(bytes: &[u8]) -> ImageFormat {
    if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        ImageFormat::Gif
    } else {
        ImageFormat::Webp
    }
}

enum DiskBatchItem {
    Fresh {
        url: String,
        bytes: Vec<u8>,
        light_backdrop: bool,
    },
    Stale {
        url: String,
        bytes: Vec<u8>,
        light_backdrop: bool,
    },
    Miss {
        url: String,
    },
}

struct NetworkBatchItem {
    url: String,
    is_stale_revalidate: bool,
    outcome: FetchOutcome,
}

enum FetchOutcome {
    Loaded(Vec<u8>, bool),
    Cancelled,
    Failed(String),
}

fn release_in_flight_batch(
    community: &Entity<CommunityStoreState>,
    epoch: u64,
    urls: impl IntoIterator<Item = String>,
    cx: &mut App,
) {
    community.update(cx, |s, _cx| {
        if s.icon_cache_epoch == epoch {
            for url in urls {
                s.icon_in_flight.remove(&url);
            }
        }
    });
}

/// 重新预取当前社区列表或详情页可见项目的图标（用于离开下载页清空 L1 后再次切回时快速从磁盘缓存恢复）。
pub(crate) fn prefetch_current_community_icons(cx: &mut App) {
    let community = cx.global::<AppState>().community.clone();
    let batch = community.update(cx, |s, _cx| {
        let is_detail = s.selected_project.is_some();
        let mut urls = Vec::new();
        if let Some(detail) = &s.selected_project {
            if let Some(url) = &detail.icon_url {
                urls.push(url.clone());
            }
            for dep in s.dependency_projects.values() {
                if let Some(url) = &dep.icon_url {
                    urls.push(url.clone());
                }
            }
        } else {
            if s.searching {
                return None;
            }
            for hit in &s.hits {
                if let Some(url) = &hit.icon_url {
                    urls.push(url.clone());
                }
            }
        }

        // 仅当确实存在尚未入缓存且未在途拉取的图标时才重置批次令牌，
        // 避免误取消刚发起的搜索/详情预取批次导致整页图标全部被跳过。
        let has_missing = urls.iter().any(|raw| {
            let trimmed = raw.trim();
            is_http_icon_url(trimmed)
                && !s.icon_lru.contains(trimmed)
                && !s.icon_in_flight.contains(trimmed)
        });
        if !has_missing {
            return None;
        }

        let cancel = if is_detail {
            s.reset_detail_icon_batch()
        } else {
            s.reset_search_icon_batch()
        };
        Some((urls, cancel))
    });
    if let Some((urls, cancel)) = batch {
        prefetch_icons(urls, cancel, cx);
    }
}

/// 批量预取社区项目图标至 L1 LRU 缓存（单阻塞线程批量读盘 + 有界并发网络拉取 + 合并节流通知）。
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

    if pending.is_empty() {
        return;
    }

    let (disk_tx, mut disk_rx) = mpsc::channel::<DiskBatchItem>(ICON_BATCH_CHANNEL_CAPACITY);
    let urls_for_disk = pending.clone();
    let cache_for_disk = Arc::clone(&image_cache);
    let cancel_for_disk = cancel.clone();

    let Some(disk_task) = TokioRuntime::spawn(cx, async move {
        let _ = tokio::task::spawn_blocking(move || {
            for url in urls_for_disk {
                if cancel_for_disk.is_cancelled() {
                    break;
                }
                let item = match cache_for_disk.get_cached_image_with_bytes(&url) {
                    Ok(CacheLookup::Fresh((cached, bytes))) if !bytes.is_empty() => {
                        DiskBatchItem::Fresh {
                            url,
                            bytes,
                            light_backdrop: cached.light_backdrop.unwrap_or(false),
                        }
                    }
                    Ok(CacheLookup::Stale((cached, bytes))) if !bytes.is_empty() => {
                        DiskBatchItem::Stale {
                            url,
                            bytes,
                            light_backdrop: cached.light_backdrop.unwrap_or(false),
                        }
                    }
                    Ok(CacheLookup::Miss) | Ok(_) | Err(_) => DiskBatchItem::Miss { url },
                };
                if disk_tx.blocking_send(item).is_err() {
                    break;
                }
            }
        })
        .await;
    }) else {
        release_in_flight_batch(&community, epoch, pending, cx);
        return;
    };

    cx.spawn(async move |cx: &mut AsyncApp| {
        let _disk_task = disk_task;
        let mut remaining: HashSet<String> = pending.into_iter().collect();
        let mut network_queue: Vec<(String, bool)> = Vec::new();

        while let Some(first) = disk_rx.recv().await {
            let mut batch = vec![first];
            while let Ok(more) = disk_rx.try_recv() {
                batch.push(more);
            }

            let stale_or_miss = cx.update(|cx| {
                let mut to_fetch = Vec::new();
                community.update(cx, |s, cx| {
                    if s.icon_cache_epoch != epoch {
                        return;
                    }
                    let mut updated = false;
                    for item in batch {
                        match item {
                            DiskBatchItem::Fresh {
                                url,
                                bytes,
                                light_backdrop,
                            } => {
                                remaining.remove(&url);
                                s.icon_in_flight.remove(&url);
                                s.icon_failed_until.remove(&url);
                                let fmt = detect_image_format(&bytes);
                                let icon = CachedIcon::new(
                                    Arc::new(Image::from_bytes(fmt, bytes)),
                                    light_backdrop,
                                );
                                s.icon_lru.insert_with_cx(url, icon, cx);
                                updated = true;
                            }
                            DiskBatchItem::Stale {
                                url,
                                bytes,
                                light_backdrop,
                            } => {
                                s.icon_failed_until.remove(&url);
                                let fmt = detect_image_format(&bytes);
                                let icon = CachedIcon::new(
                                    Arc::new(Image::from_bytes(fmt, bytes)),
                                    light_backdrop,
                                );
                                s.icon_lru.insert_with_cx(url.clone(), icon, cx);
                                updated = true;
                                if cancel.is_cancelled() {
                                    remaining.remove(&url);
                                    s.icon_in_flight.remove(&url);
                                } else {
                                    to_fetch.push((url, true));
                                }
                            }
                            DiskBatchItem::Miss { url } => {
                                if cancel.is_cancelled() {
                                    remaining.remove(&url);
                                    s.icon_in_flight.remove(&url);
                                } else {
                                    to_fetch.push((url, false));
                                }
                            }
                        }
                    }
                    if updated {
                        cx.notify();
                    }
                });
                to_fetch
            });

            network_queue.extend(stale_or_miss);
        }

        // 清理因中途取消而未进入网络队列的残留 in_flight 键
        let queued_urls: HashSet<String> = network_queue.iter().map(|(u, _)| u.clone()).collect();
        let leftover: Vec<String> = remaining
            .into_iter()
            .filter(|u| !queued_urls.contains(u))
            .collect();
        if !leftover.is_empty() {
            cx.update(|cx| release_in_flight_batch(&community, epoch, leftover, cx));
        }

        if !network_queue.is_empty() && !cancel.is_cancelled() {
            cx.update(|cx| {
                spawn_network_icon_batch(network_queue, image_cache, community, epoch, cancel, cx);
            });
        } else if !network_queue.is_empty() {
            let cancelled_urls: Vec<String> = network_queue.into_iter().map(|(u, _)| u).collect();
            cx.update(|cx| release_in_flight_batch(&community, epoch, cancelled_urls, cx));
        }
    })
    .detach();
}

/// 在单个有界并发任务中批量拉取未命中/陈旧图标（直接复用内存字节与 `light_backdrop`，消除落盘重读与二次解码）。
fn spawn_network_icon_batch(
    queue: Vec<(String, bool)>,
    image_cache: Arc<ImageCache>,
    community: Entity<CommunityStoreState>,
    epoch: u64,
    cancel: CancellationToken,
    cx: &mut App,
) {
    let all_urls: HashSet<String> = queue.iter().map(|(u, _)| u.clone()).collect();
    let (net_tx, mut net_rx) = mpsc::channel::<NetworkBatchItem>(ICON_BATCH_CHANNEL_CAPACITY);
    let cancel_for_net = cancel.clone();

    let Some(net_task) = TokioRuntime::spawn(cx, async move {
        let mut iter = queue.into_iter();
        let mut join_set = JoinSet::new();
        let max_in_flight = DEFAULT_IMAGE_CONCURRENCY.max(1);

        let spawn_one = |set: &mut JoinSet<NetworkBatchItem>,
                         url: String,
                         is_stale_revalidate: bool,
                         cache: Arc<ImageCache>,
                         token: CancellationToken| {
            set.spawn(async move {
                let outcome = match cache.fetch_and_cache_with_bytes(&url, token).await {
                    Ok((cached, bytes)) if !bytes.is_empty() => {
                        FetchOutcome::Loaded(bytes, cached.light_backdrop.unwrap_or(false))
                    }
                    Ok(_) => FetchOutcome::Failed("cached icon bytes are empty".to_owned()),
                    Err(err) if err.is_cancelled() => FetchOutcome::Cancelled,
                    Err(err) => FetchOutcome::Failed(err.to_string()),
                };
                NetworkBatchItem {
                    url,
                    is_stale_revalidate,
                    outcome,
                }
            });
        };

        for _ in 0..max_in_flight {
            if cancel_for_net.is_cancelled() {
                break;
            }
            if let Some((url, is_stale)) = iter.next() {
                spawn_one(
                    &mut join_set,
                    url,
                    is_stale,
                    Arc::clone(&image_cache),
                    cancel_for_net.clone(),
                );
            } else {
                break;
            }
        }

        while let Some(res) = join_set.join_next().await {
            if let Ok(item) = res
                && net_tx.send(item).await.is_err()
            {
                break;
            }
            if !cancel_for_net.is_cancelled()
                && let Some((url, is_stale)) = iter.next()
            {
                spawn_one(
                    &mut join_set,
                    url,
                    is_stale,
                    Arc::clone(&image_cache),
                    cancel_for_net.clone(),
                );
            }
        }
    }) else {
        release_in_flight_batch(&community, epoch, all_urls, cx);
        return;
    };

    cx.spawn(async move |cx: &mut AsyncApp| {
        let _net_task = net_task;
        let mut pending_urls = all_urls;

        while let Some(first) = net_rx.recv().await {
            let mut batch = vec![first];
            while let Ok(more) = net_rx.try_recv() {
                batch.push(more);
            }

            cx.update(|cx| {
                community.update(cx, |s, cx| {
                    if s.icon_cache_epoch != epoch {
                        return;
                    }
                    let mut updated = false;
                    for item in batch {
                        pending_urls.remove(&item.url);
                        s.icon_in_flight.remove(&item.url);
                        match item.outcome {
                            FetchOutcome::Loaded(bytes, light_backdrop) => {
                                let fmt = detect_image_format(&bytes);
                                let icon = CachedIcon::new(
                                    Arc::new(Image::from_bytes(fmt, bytes)),
                                    light_backdrop,
                                );
                                s.icon_failed_until.remove(&item.url);
                                s.icon_lru.insert_with_cx(item.url, icon, cx);
                                updated = true;
                            }
                            FetchOutcome::Cancelled => {}
                            FetchOutcome::Failed(detail) => {
                                if item.is_stale_revalidate {
                                    tracing::debug!(
                                        url = %item.url,
                                        %detail,
                                        "stale icon revalidation failed, keeping cached L1 icon"
                                    );
                                } else {
                                    tracing::debug!(
                                        url = %item.url,
                                        %detail,
                                        "icon fetch failed, entering failure backoff"
                                    );
                                    s.icon_failed_until
                                        .insert(item.url, Instant::now() + ICON_FAILURE_BACKOFF);
                                }
                            }
                        }
                    }
                    if updated {
                        cx.notify();
                    }
                });
            });
        }

        if !pending_urls.is_empty() {
            cx.update(|cx| release_in_flight_batch(&community, epoch, pending_urls, cx));
        }
    })
    .detach();
}

//! 社区图标磁盘批量读盘预取管线。

use std::collections::HashSet;
use std::sync::Arc;
use std::time::Instant;

use gpui_kit::{App, AsyncApp, Entity, Image, ImageFormat};
use silex_content::cache::CacheLookup;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

use crate::app::AppState;
use crate::features::community::CommunityStoreGlobal;
use crate::features::community::core::icons::network::spawn_network_icon_batch;
use crate::features::community::core::store::CommunityStoreState;
use crate::infra::runtime::TokioRuntime;
use crate::ui::icon_cache::CachedIcon;

/// 磁盘批量读盘与网络拉取结果通道容量。
pub(super) const ICON_BATCH_CHANNEL_CAPACITY: usize = 32;

fn is_http_icon_url(url: &str) -> bool {
    url.starts_with("http://") || url.starts_with("https://")
}

pub(super) fn detect_image_format(bytes: &[u8]) -> ImageFormat {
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

pub(super) fn release_in_flight_batch(
    community: &Entity<CommunityStoreState>,
    epoch: u64,
    urls: impl IntoIterator<Item = String>,
    cx: &mut App,
) {
    community.update(cx, |s, _cx| {
        if s.icons.cache_epoch == epoch {
            for url in urls {
                s.icons.in_flight.remove(&url);
            }
        }
    });
}

/// 重新预取当前社区列表或详情页可见项目的图标（用于离开下载页清空 L1 后再次切回时快速从磁盘缓存恢复）。
pub(crate) fn prefetch_current_community_icons(cx: &mut App) {
    let community = CommunityStoreGlobal::entity(cx);
    let batch = community.update(cx, |s, _cx| {
        let now = Instant::now();
        s.icons.failed_until.retain(|_, until| *until > now);
        let is_detail = s.detail.selected_project.is_some();
        let needs_fetch = |raw: &str| {
            let trimmed = raw.trim();
            is_http_icon_url(trimmed)
                && !s.icons.lru.contains(trimmed)
                && !s.icons.in_flight.contains(trimmed)
                && !s.icons.failed_until.contains_key(trimmed)
        };
        let mut urls = Vec::new();
        if let Some(detail) = &s.detail.selected_project {
            if let Some(url) = detail.icon_url.as_deref()
                && needs_fetch(url)
            {
                urls.push(url.to_owned());
            }
            for dep in s.detail.dependency_projects.values() {
                if let Some(url) = dep.icon_url.as_deref()
                    && needs_fetch(url)
                {
                    urls.push(url.to_owned());
                }
            }
        } else {
            if s.search.searching {
                return None;
            }
            for hit in &s.search.hits {
                if let Some(url) = hit.icon_url.as_deref()
                    && needs_fetch(url)
                {
                    urls.push(url.to_owned());
                }
            }
        }

        if urls.is_empty() {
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

    let (image_cache, community) = (
        cx.global::<AppState>().image_cache(),
        CommunityStoreGlobal::entity(cx),
    );
    let Some(image_cache) = image_cache else {
        return;
    };

    let (pending, epoch) = community.update(cx, |s, _cx| {
        let now = Instant::now();
        s.icons.failed_until.retain(|_, until| *until > now);

        let mut accepted = Vec::new();
        for raw in urls {
            let trimmed = raw.trim();
            if !is_http_icon_url(trimmed) {
                continue;
            }
            if s.icons.lru.contains(trimmed)
                || s.icons.in_flight.contains(trimmed)
                || s.icons.failed_until.contains_key(trimmed)
            {
                continue;
            }
            let normalized = if trimmed.len() == raw.len() {
                raw
            } else {
                trimmed.to_owned()
            };
            s.icons.in_flight.insert(normalized.clone());
            accepted.push(normalized);
        }
        (accepted, s.icons.cache_epoch)
    });

    if pending.is_empty() {
        return;
    }

    let (disk_tx, mut disk_rx) = mpsc::channel::<DiskBatchItem>(ICON_BATCH_CHANNEL_CAPACITY);
    let urls_for_disk = pending.clone();
    let cache_for_disk = Arc::clone(&image_cache);
    let cancel_for_disk = cancel.clone();

    let Some(disk_task) = TokioRuntime::spawn(cx, async move {
        drop(
            tokio::task::spawn_blocking(move || {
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
            .await,
        );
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
                    if s.icons.cache_epoch != epoch {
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
                                s.icons.in_flight.remove(&url);
                                s.icons.failed_until.remove(&url);
                                let fmt = detect_image_format(&bytes);
                                let icon = CachedIcon::new(
                                    Arc::new(Image::from_bytes(fmt, bytes)),
                                    light_backdrop,
                                );
                                s.icons.lru.insert_with_cx(url, icon, cx);
                                updated = true;
                            }
                            DiskBatchItem::Stale {
                                url,
                                bytes,
                                light_backdrop,
                            } => {
                                s.icons.failed_until.remove(&url);
                                let fmt = detect_image_format(&bytes);
                                let icon = CachedIcon::new(
                                    Arc::new(Image::from_bytes(fmt, bytes)),
                                    light_backdrop,
                                );
                                s.icons.lru.insert_with_cx(url.clone(), icon, cx);
                                updated = true;
                                if cancel.is_cancelled() {
                                    remaining.remove(&url);
                                    s.icons.in_flight.remove(&url);
                                } else {
                                    to_fetch.push((url, true));
                                }
                            }
                            DiskBatchItem::Miss { url } => {
                                if cancel.is_cancelled() {
                                    remaining.remove(&url);
                                    s.icons.in_flight.remove(&url);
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
        let queued_urls: HashSet<&str> = network_queue.iter().map(|(u, _)| u.as_str()).collect();
        let leftover: Vec<String> = remaining
            .into_iter()
            .filter(|u| !queued_urls.contains(u.as_str()))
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

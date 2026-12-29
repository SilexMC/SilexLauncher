//! 社区图标有界并发网络批量拉取与回写管线。

use std::collections::HashSet;
use std::sync::Arc;
use std::time::Instant;

use gpui_kit::{App, AsyncApp, Entity, Image};
use silex_content::cache::{DEFAULT_IMAGE_CONCURRENCY, ImageCache};
use tokio::sync::mpsc;
use tokio::task::JoinSet;
use tokio_util::sync::CancellationToken;

use crate::features::community::core::icons::cache::{CachedIcon, ICON_FAILURE_BACKOFF};
use crate::features::community::core::icons::loader::{
    ICON_BATCH_CHANNEL_CAPACITY, detect_image_format, release_in_flight_batch,
};
use crate::features::community::core::store::CommunityStoreState;
use crate::infra::runtime::TokioRuntime;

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

/// 在单个有界并发任务中批量拉取未命中/陈旧图标（直接复用内存字节与 `light_backdrop`，消除落盘重读与二次解码）。
pub(super) fn spawn_network_icon_batch(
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
                    if s.icons.cache_epoch != epoch {
                        return;
                    }
                    let mut updated = false;
                    for item in batch {
                        pending_urls.remove(&item.url);
                        s.icons.in_flight.remove(&item.url);
                        match item.outcome {
                            FetchOutcome::Loaded(bytes, light_backdrop) => {
                                let fmt = detect_image_format(&bytes);
                                let icon = CachedIcon::new(
                                    Arc::new(Image::from_bytes(fmt, bytes)),
                                    light_backdrop,
                                );
                                s.icons.failed_until.remove(&item.url);
                                s.icons.lru.insert_with_cx(item.url, icon, cx);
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
                                    s.icons
                                        .failed_until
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

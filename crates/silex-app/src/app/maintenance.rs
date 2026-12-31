//! 启动后台远程缓存维护任务（孤儿图片清理 -> 硬 TTL 过期清理 -> 配额淘汰 -> 自适应物理回收）。

use std::sync::Arc;

use gpui_kit::App;
use silex_content::cache::RemoteCache;

use crate::infra::runtime::TokioRuntime;

/// 派发启动期后台远程缓存维护流水线（不阻塞 UI 启动）。
pub(crate) fn spawn_startup_cache_maintenance(cx: &mut App, cache: Arc<RemoteCache>) {
    let _ = TokioRuntime::spawn(cx, async move {
        drop(
            tokio::task::spawn_blocking(move || {
                match cache.cleanup_orphan_image_files() {
                    Ok(removed) if removed > 0 => {
                        tracing::info!(removed, "cleaned up orphan cached image files on startup");
                    }
                    Ok(_) => {}
                    Err(err) => {
                        tracing::warn!(%err, "failed to cleanup orphan cached image files");
                    }
                }
                match cache.prune_expired_metadata() {
                    Ok(pruned) if pruned > 0 => {
                        tracing::info!(
                            pruned,
                            "pruned expired remote metadata cache entries on startup"
                        );
                    }
                    Ok(_) => {}
                    Err(err) => {
                        tracing::warn!(%err, "failed to prune expired remote metadata cache");
                    }
                }
                match cache.evict_to_budget() {
                    Ok(report) if report.evicted_metadata > 0 || report.evicted_images > 0 => {
                        tracing::info!(
                            evicted_metadata = report.evicted_metadata,
                            evicted_images = report.evicted_images,
                            "evicted oversized remote cache entries to budget on startup"
                        );
                    }
                    Ok(_) => {}
                    Err(err) => {
                        tracing::warn!(%err, "failed to evict remote cache to budget");
                    }
                }
                match cache.compact_storage() {
                    Ok(true) => {
                        tracing::info!("compacted remote cache sqlite storage on startup");
                    }
                    Ok(false) => {}
                    Err(err) => {
                        tracing::warn!(%err, "failed to compact remote cache storage");
                    }
                }
            })
            .await,
        );
    });
}

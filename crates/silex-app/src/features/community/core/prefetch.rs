//! Modrinth 社区资源列表批量预热（`get_projects` 单事务批量写盘）与悬停 250ms 防抖内存热槽预取。

mod registry;

use std::collections::HashSet;
use std::sync::Arc;
use std::time::Duration;

use gpui_kit::App;
use silex_content::cache::RemoteCache;
use silex_content::modrinth::{ModrinthClient, ProjectDetail, ProjectVersion};

use crate::features::community::core::detail::{
    CachedSlot, ProjectBundleRequest, fetch_project_bundle,
};
use crate::features::community::core::store::cache::{
    PROJECT_SOFT_TTL, VERSIONS_SOFT_TTL, cache_get_json_with_meta, cache_peek_metadata,
    cache_put_projects_batch, project_cache_key, versions_cache_key,
};
use crate::infra::runtime::TokioRuntime;
use crate::state::AppState;

pub(crate) use registry::{HoverHotBundle, PrefetchBundleOutcome, PrefetchRegistry};
pub(super) use registry::{SingleflightSlot, wait_for_prefetch};

/// 单次搜索列表批量预热的最大项目 ID 数量。
pub(super) const BATCH_PREFETCH_LIMIT: usize = 20;

/// 悬停触发预取前的防抖延迟（250ms，快速扫过列表不发任何请求）。
const HOVER_PREFETCH_DEBOUNCE: Duration = Duration::from_millis(250);

/// 过滤待批量预热的项目 ID：截断至 `limit`、去重并用 `peek_metadata_meta` 零反序列化跳过 `Fresh` 条目。
pub(super) fn filter_batch_prefetch_ids(
    remote_cache: &Option<Arc<RemoteCache>>,
    project_ids: &[String],
    limit: usize,
) -> Vec<String> {
    filter_batch_prefetch_ids_with_ttl(remote_cache, project_ids, limit, PROJECT_SOFT_TTL)
}

fn filter_batch_prefetch_ids_with_ttl(
    remote_cache: &Option<Arc<RemoteCache>>,
    project_ids: &[String],
    limit: usize,
    soft_ttl: Duration,
) -> Vec<String> {
    let mut seen = HashSet::with_capacity(project_ids.len().min(limit));
    let mut missing = Vec::new();
    for raw_id in project_ids {
        let id = raw_id.trim();
        if id.is_empty() || !seen.insert(id.to_owned()) {
            continue;
        }
        if !cache_peek_metadata(remote_cache, &project_cache_key(id), soft_ttl).is_fresh() {
            missing.push(id.to_owned());
        }
        if seen.len() >= limit {
            break;
        }
    }
    missing
}

/// 在后台使用单次 `get_projects` 批量请求预热当前搜索页的缺失/过期项目详情，并以单事务批量写盘。
pub(super) fn prefetch_search_projects_batch(cx: &mut App, project_ids: Vec<String>) {
    let (http_client, mirror, remote_cache, community) = {
        let app = cx.global::<AppState>();
        (
            app.http_client(),
            app.mirror_provider(),
            app.remote_cache(),
            crate::features::community::CommunityStoreGlobal::entity(cx),
        )
    };

    let cancel = community.update(cx, |s, _| {
        if project_ids.is_empty() {
            s.cancel_batch_prefetch();
            None
        } else {
            Some(s.reset_batch_prefetch())
        }
    });
    let Some(cancel) = cancel else {
        return;
    };

    let Some(task) = TokioRuntime::spawn(cx, async move {
        if cancel.is_cancelled() {
            return;
        }
        let cache_for_filter = remote_cache.clone();
        let ids_for_filter = project_ids;
        let Ok(missing_ids) = tokio::task::spawn_blocking(move || {
            filter_batch_prefetch_ids(&cache_for_filter, &ids_for_filter, BATCH_PREFETCH_LIMIT)
        })
        .await
        else {
            return;
        };
        if missing_ids.is_empty() || cancel.is_cancelled() {
            return;
        }

        let api = ModrinthClient::new(http_client).with_mirror_provider(mirror);
        match api.get_projects(&missing_ids, cancel).await {
            Ok(projects) if !projects.is_empty() => {
                let _ = tokio::task::spawn_blocking(move || {
                    cache_put_projects_batch(&remote_cache, &projects);
                })
                .await;
            }
            Ok(_) => {}
            Err(err) if err.is_cancelled() => {}
            Err(err) => {
                tracing::debug!(
                    %err,
                    count = missing_ids.len(),
                    "batch modrinth project prefetch failed"
                );
            }
        }
    }) else {
        return;
    };
    task.detach();
}

/// 取消尚未触发的悬停预取防抖定时器（不取消已在途的预取请求）。
pub(crate) fn cancel_hover_prefetch_debounce(cx: &mut App) {
    let community = crate::features::community::CommunityStoreGlobal::entity(cx);
    community.update(cx, |s, _| s.cancel_hover_prefetch_debounce());
}

/// 为悬停行安排 250ms 防抖预取：零反序列化预检后在后台并发拉取，结果仅存短期内存热槽、绝不直接写盘。
pub(crate) fn schedule_hover_prefetch(cx: &mut App, project_id: String) {
    let trimmed = project_id.trim();
    if trimmed.is_empty() {
        cancel_hover_prefetch_debounce(cx);
        return;
    }
    let project_id = trimmed.to_owned();

    let (http_client, mirror, remote_cache, community) = {
        let app = cx.global::<AppState>();
        (
            app.http_client(),
            app.mirror_provider(),
            app.remote_cache(),
            crate::features::community::CommunityStoreGlobal::entity(cx),
        )
    };

    let (debounce_cancel, registry, l1_cache) = community.update(cx, |s, _| {
        (
            s.reset_hover_prefetch_debounce(),
            Arc::clone(&s.prefetch_registry),
            Arc::clone(&s.l1_cache),
        )
    });

    let Some(task) = TokioRuntime::spawn(cx, async move {
        tokio::select! {
            biased;
            () = debounce_cancel.cancelled() => return,
            () = tokio::time::sleep(HOVER_PREFETCH_DEBOUNCE) => {}
        }
        if debounce_cancel.is_cancelled() {
            return;
        }

        if registry.has_hover_hot_slot(&project_id) {
            return;
        }
        if l1_cache
            .get_project(&project_id, PROJECT_SOFT_TTL)
            .is_fresh()
            && l1_cache
                .get_versions(&project_id, VERSIONS_SOFT_TTL)
                .is_fresh()
        {
            return;
        }

        let proj_key = project_cache_key(&project_id);
        let vers_key = versions_cache_key(&project_id);

        // 先用 peek_metadata_meta 做零反序列化、零解压新鲜度预检
        let cache_for_peek = remote_cache.clone();
        let pk_for_peek = proj_key.clone();
        let vk_for_peek = vers_key.clone();
        let Ok((proj_meta, vers_meta)) = tokio::task::spawn_blocking(move || {
            (
                cache_peek_metadata(&cache_for_peek, &pk_for_peek, PROJECT_SOFT_TTL),
                cache_peek_metadata(&cache_for_peek, &vk_for_peek, VERSIONS_SOFT_TTL),
            )
        })
        .await
        else {
            return;
        };
        if proj_meta.is_fresh() && vers_meta.is_fresh() {
            return;
        }

        let Some(guard) = registry.register_hover_prefetch(&project_id) else {
            return;
        };
        let fetch_cancel = guard.cancel_token();

        // 仅在需要携带旧缓存做条件校验或补齐单侧 Fresh 数据时才在后台读盘反序列化
        let cache_for_read = remote_cache.clone();
        let pk_for_read = proj_key.clone();
        let vk_for_read = vers_key.clone();
        let proj_is_miss = proj_meta.is_miss();
        let vers_is_miss = vers_meta.is_miss();
        let Ok((proj_slot, vers_slot)) = tokio::task::spawn_blocking(move || {
            let p = if proj_is_miss {
                CachedSlot::Miss
            } else {
                CachedSlot::from(cache_get_json_with_meta::<ProjectDetail>(
                    &cache_for_read,
                    &pk_for_read,
                    PROJECT_SOFT_TTL,
                ))
            };
            let v = if vers_is_miss {
                CachedSlot::Miss
            } else {
                CachedSlot::from(cache_get_json_with_meta::<Vec<ProjectVersion>>(
                    &cache_for_read,
                    &vk_for_read,
                    VERSIONS_SOFT_TTL,
                ))
            };
            (p, v)
        })
        .await
        else {
            guard.complete(PrefetchBundleOutcome::Failed);
            return;
        };

        let result = fetch_project_bundle(ProjectBundleRequest {
            http_client,
            mirror,
            remote_cache,
            project_id: project_id.clone(),
            proj_key,
            vers_key,
            proj_slot,
            vers_slot,
            persist_to_disk: false,
            cancel: fetch_cancel,
        })
        .await;

        match result {
            Ok(bundle) => {
                let detail = Arc::new(bundle.detail);
                let versions = Arc::new(bundle.versions);
                registry.put_hover_hot_slot(
                    &project_id,
                    HoverHotBundle {
                        detail: Arc::clone(&detail),
                        versions: Arc::clone(&versions),
                        proj_validators: bundle.proj_validators,
                        vers_validators: bundle.vers_validators,
                    },
                );
                guard.complete(PrefetchBundleOutcome::Ready {
                    detail: Box::new((*detail).clone()),
                    versions: (*versions).clone(),
                    any_changed: bundle.any_changed,
                });
            }
            Err(err) => {
                if !err.is_cancelled() {
                    tracing::debug!(
                        %err,
                        project_id = %project_id,
                        "hover modrinth project prefetch failed"
                    );
                }
                guard.complete(PrefetchBundleOutcome::Failed);
            }
        }
    }) else {
        return;
    };
    task.detach();
}

#[cfg(test)]
#[path = "../../../../tests/unit/community/prefetch.rs"]
mod tests;

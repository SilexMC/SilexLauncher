//! Modrinth 社区资源检索后台网络条件请求、写盘与离线陈旧降级（Stale-If-Error）执行器。

use std::sync::Arc;

use gpui_kit::{App, AsyncApp, Entity};
use silex_content::cache::RemoteCache;
use silex_content::modrinth::{
    CacheValidators, ConditionalResponse, ModrinthClient, SearchHit, SearchQuery, SearchResult,
};
use silex_core::net::MirrorProvider;
use tokio_util::sync::CancellationToken;

use crate::features::community::CommunityStoreState;
use crate::features::community::core::icons;
use crate::features::community::core::prefetch::{
    BATCH_PREFETCH_LIMIT, prefetch_search_projects_batch,
};
use crate::features::community::core::store::cache::{
    SEARCH_CACHE_CATEGORY, cache_get_json_stale_fallback, cache_put_json_with_validators,
    cache_touch_revalidated,
};
use crate::features::community::core::store::l1_cache::CommunityL1Cache;
use crate::infra::runtime::TokioRuntime;

/// 提取搜索结果页中全部非空图标 URL。
pub(super) fn collect_hit_icon_urls(hits: &[SearchHit]) -> Vec<String> {
    hits.iter().filter_map(|h| h.icon_url.clone()).collect()
}

/// 提取搜索结果页中用于批量预热的前 `BATCH_PREFETCH_LIMIT` 个项目 ID。
pub(super) fn collect_hit_project_ids(hits: &[SearchHit]) -> Vec<String> {
    hits.iter()
        .take(BATCH_PREFETCH_LIMIT)
        .map(|h| h.project_id.clone())
        .collect()
}

/// 后台搜索网络请求上下文。
pub(super) struct SearchNetworkRequest {
    pub(super) http_client: reqwest::Client,
    pub(super) mirror: Arc<dyn MirrorProvider>,
    pub(super) remote_cache: Option<Arc<RemoteCache>>,
    pub(super) l1_cache: Arc<CommunityL1Cache>,
    pub(super) modrinth: Entity<CommunityStoreState>,
    pub(super) query: SearchQuery,
    pub(super) cache_key: String,
    pub(super) stale_validators: Option<CacheValidators>,
    pub(super) silent_revalidate: bool,
    pub(super) seq: u64,
    pub(super) cancel: CancellationToken,
    pub(super) icon_cancel: CancellationToken,
}

/// 派发后台条件搜索请求：成功时更新 L1 与 SQLite L2；离线/全镜像失败时走 Stale-If-Error 降级。
pub(super) fn spawn_search_network_task(cx: &mut App, req: SearchNetworkRequest) {
    let SearchNetworkRequest {
        http_client,
        mirror,
        remote_cache,
        l1_cache,
        modrinth,
        query,
        cache_key,
        stale_validators,
        silent_revalidate,
        seq,
        cancel,
        icon_cancel,
    } = req;

    let Some(task) = TokioRuntime::spawn(cx, async move {
        let api = ModrinthClient::new(http_client).with_mirror_provider(mirror);
        match api
            .search_conditional(&query, stale_validators.as_ref(), cancel)
            .await
        {
            Ok(ConditionalResponse::NotModified {
                etag,
                last_modified,
            }) => {
                l1_cache.touch_search(&cache_key, etag.as_deref(), last_modified.as_deref());
                drop(
                    tokio::task::spawn_blocking(move || {
                        cache_touch_revalidated(
                            &remote_cache,
                            &cache_key,
                            etag.as_deref(),
                            last_modified.as_deref(),
                        );
                    })
                    .await,
                );
                Ok::<_, silex_content::ContentError>(None)
            }
            Ok(ConditionalResponse::Modified {
                value,
                etag,
                last_modified,
            }) => {
                let validators = CacheValidators {
                    etag,
                    last_modified,
                };
                let value = Arc::new(value);
                l1_cache.put_search(cache_key.clone(), Arc::clone(&value), validators.clone());
                let cache_bg = remote_cache;
                let key_bg = cache_key;
                let value_bg = Arc::clone(&value);
                drop(
                    tokio::task::spawn_blocking(move || {
                        cache_put_json_with_validators(
                            &cache_bg,
                            &key_bg,
                            SEARCH_CACHE_CATEGORY,
                            value_bg.as_ref(),
                            &validators,
                        );
                    })
                    .await,
                );
                Ok(Some(value))
            }
            Err(err) if err.is_cancelled() => Err(err),
            Err(err) => {
                if silent_revalidate {
                    Err(err)
                } else {
                    let cache_bg = remote_cache;
                    let key_bg = cache_key;
                    let fallback = tokio::task::spawn_blocking(move || {
                        cache_get_json_stale_fallback::<SearchResult>(&cache_bg, &key_bg)
                    })
                    .await
                    .ok()
                    .flatten();
                    if let Some(res) = fallback {
                        tracing::warn!(%err, "modrinth search failed; falling back to local stale cache");
                        Ok(Some(Arc::new(res)))
                    } else {
                        Err(err)
                    }
                }
            }
        }
    }) else {
        return;
    };

    cx.spawn(async move |cx: &mut AsyncApp| {
        let outcome = task.await;
        cx.update(|cx| {
            let (prefetch_urls, prefetch_ids) = modrinth.update(cx, |s, cx| {
                if s.search.seq != seq {
                    return (None, None);
                }
                if !silent_revalidate {
                    s.search.searching = false;
                }
                s.search.cancel = None;
                let mut urls = None;
                let mut project_ids = None;
                let mut should_notify = !silent_revalidate;
                match outcome {
                    Ok(Ok(Some(res))) => {
                        urls = Some(collect_hit_icon_urls(&res.hits));
                        project_ids = Some(collect_hit_project_ids(&res.hits));
                        s.search.total_hits = res.total_hits;
                        s.search.offset = res.offset;
                        s.search.hits = match Arc::try_unwrap(res) {
                            Ok(owned) => owned.hits,
                            Err(shared) => shared.hits.clone(),
                        };
                        s.last_error = None;
                        should_notify = true;
                    }
                    Ok(Ok(None)) => {}
                    Ok(Err(err)) if err.is_cancelled() => {}
                    Ok(Err(err)) => {
                        if silent_revalidate {
                            tracing::warn!(%err, "silent modrinth search revalidation failed, keeping stale hits");
                        } else {
                            s.last_error = Some(err.to_string());
                        }
                    }
                    Err(err) => {
                        if silent_revalidate {
                            tracing::warn!(%err, "silent modrinth search revalidation task failed, keeping stale hits");
                        } else {
                            s.last_error = Some(err.to_string());
                        }
                    }
                }
                if should_notify {
                    cx.notify();
                }
                (urls, project_ids)
            });
            if let Some(urls) = prefetch_urls {
                icons::prefetch_icons(urls, icon_cancel, cx);
            }
            if let Some(project_ids) = prefetch_ids {
                prefetch_search_projects_batch(cx, project_ids);
            }
        });
    })
    .detach();
}

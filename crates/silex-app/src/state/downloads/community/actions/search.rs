//! Modrinth 社区资源检索与分页异步动作。

use gpui_kit::{App, AsyncApp};
use silex_content::cache::CacheLookup;
use silex_content::modrinth::{
    CacheValidators, ConditionalResponse, ModrinthClient, ProjectType, SearchHit, SearchResult,
};
use tokio_util::sync::CancellationToken;

use crate::runtime::TokioRuntime;
use crate::state::AppState;
use crate::state::downloads::community::actions::cache::{
    SEARCH_CACHE_CATEGORY, SEARCH_SOFT_TTL, cache_get_json_with_meta,
    cache_put_json_with_validators, cache_touch_revalidated, canonical_search_cache_key,
};
use crate::state::downloads::community::actions::prefetch::{
    BATCH_PREFETCH_LIMIT, prefetch_search_projects_batch,
};
use crate::state::downloads::community::icons;

fn collect_hit_icon_urls(hits: &[SearchHit]) -> Vec<String> {
    hits.iter().filter_map(|h| h.icon_url.clone()).collect()
}

fn collect_hit_project_ids(hits: &[SearchHit]) -> Vec<String> {
    hits.iter()
        .take(BATCH_PREFETCH_LIMIT)
        .map(|h| h.project_id.clone())
        .collect()
}

/// 切换 Modrinth 项目类型并立即发起首屏检索。
pub(crate) fn switch_project_type_and_search(cx: &mut App, project_type: ProjectType) {
    let modrinth = cx.global::<AppState>().community.clone();
    modrinth.update(cx, |s, cx| s.set_project_type(project_type, cx));
    search_projects(cx, true);
}

/// 跳转到指定分页偏移量并重新发起检索。
pub(crate) fn search_page(cx: &mut App, offset: u32) {
    let modrinth = cx.global::<AppState>().community.clone();
    modrinth.update(cx, |s, cx| {
        s.offset = offset;
        cx.notify();
    });
    search_projects(cx, false);
}

/// 异步搜索 Modrinth 社区资源（自动取消前次在途搜索，启用 SWR 缓存与镜像回退）。
pub(crate) fn search_projects(cx: &mut App, reset_offset: bool) {
    let (http_client, mirror, remote_cache, modrinth) = {
        let app = cx.global::<AppState>();
        (
            app.http_client(),
            app.mirror_provider(),
            app.remote_cache(),
            app.community.clone(),
        )
    };
    let cancel = CancellationToken::new();
    let (query, seq, icon_cancel) = modrinth.update(cx, |s, cx| {
        let seq = s.cancel_search();
        let icon_cancel = s.reset_search_icon_batch();
        if reset_offset {
            s.offset = 0;
        }
        s.loaded_project_type = Some(s.project_type);
        s.last_error = None;
        cx.notify();
        (s.build_search_query(), seq, icon_cancel)
    });

    let cache_key = canonical_search_cache_key(&query);
    let mut silent_revalidate = false;
    let mut stale_validators: Option<CacheValidators> = None;

    match cache_get_json_with_meta::<SearchResult>(&remote_cache, &cache_key, SEARCH_SOFT_TTL) {
        CacheLookup::Fresh(cached) => {
            let res = cached.value;
            let icon_urls = collect_hit_icon_urls(&res.hits);
            let project_ids = collect_hit_project_ids(&res.hits);
            modrinth.update(cx, |s, cx| {
                if s.search_seq != seq {
                    return;
                }
                s.searching = false;
                s.search_cancel = None;
                s.total_hits = res.total_hits;
                s.offset = res.offset;
                s.hits = res.hits;
                cx.notify();
            });
            icons::prefetch_icons(icon_urls, icon_cancel, cx);
            prefetch_search_projects_batch(cx, project_ids);
            return;
        }
        CacheLookup::Stale(cached) => {
            let res = cached.value;
            stale_validators = Some(cached.validators);
            let icon_urls = collect_hit_icon_urls(&res.hits);
            let project_ids = collect_hit_project_ids(&res.hits);
            modrinth.update(cx, |s, cx| {
                if s.search_seq != seq {
                    return;
                }
                s.searching = false;
                s.search_cancel = Some(cancel.clone());
                s.total_hits = res.total_hits;
                s.offset = res.offset;
                s.hits = res.hits;
                cx.notify();
            });
            icons::prefetch_icons(icon_urls, icon_cancel.clone(), cx);
            prefetch_search_projects_batch(cx, project_ids);
            silent_revalidate = true;
        }
        CacheLookup::Miss => {
            modrinth.update(cx, |s, cx| {
                if s.search_seq != seq {
                    return;
                }
                s.search_cancel = Some(cancel.clone());
                s.searching = true;
                cx.notify();
            });
        }
    }

    let Some(task) = TokioRuntime::spawn(cx, async move {
        let api = ModrinthClient::new(http_client).with_mirror_provider(mirror);
        match api
            .search_conditional(&query, stale_validators.as_ref(), cancel)
            .await?
        {
            ConditionalResponse::NotModified {
                etag,
                last_modified,
            } => {
                cache_touch_revalidated(
                    &remote_cache,
                    &cache_key,
                    etag.as_deref(),
                    last_modified.as_deref(),
                );
                Ok::<_, silex_content::ContentError>(None)
            }
            ConditionalResponse::Modified {
                value,
                etag,
                last_modified,
            } => {
                let validators = CacheValidators {
                    etag,
                    last_modified,
                };
                cache_put_json_with_validators(
                    &remote_cache,
                    &cache_key,
                    SEARCH_CACHE_CATEGORY,
                    &value,
                    &validators,
                );
                Ok(Some(value))
            }
        }
    }) else {
        return;
    };

    cx.spawn(async move |cx: &mut AsyncApp| {
        let outcome = task.await;
        cx.update(|cx| {
            let (prefetch_urls, prefetch_ids) = modrinth.update(cx, |s, cx| {
                if s.search_seq != seq {
                    return (None, None);
                }
                if !silent_revalidate {
                    s.searching = false;
                }
                s.search_cancel = None;
                let mut urls = None;
                let mut project_ids = None;
                let mut should_notify = !silent_revalidate;
                match outcome {
                    Ok(Ok(Some(res))) => {
                        urls = Some(collect_hit_icon_urls(&res.hits));
                        project_ids = Some(collect_hit_project_ids(&res.hits));
                        s.total_hits = res.total_hits;
                        s.offset = res.offset;
                        s.hits = res.hits;
                        s.last_error = None;
                        should_notify = true;
                    }
                    Ok(Ok(None)) => {
                        // HTTP 304 Not Modified：缓存时间戳已刷新，无需重复重绘列表。
                    }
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

//! Modrinth 社区资源检索与分页异步动作入口（L1 内存热缓存优先，L2 读取移出主线程）。

mod fetch;

use std::sync::Arc;

use gpui_kit::{App, AsyncApp, Entity};
use silex_content::cache::CacheLookup;
use silex_content::modrinth::{ProjectType, SearchResult};
use tokio_util::sync::CancellationToken;

use crate::app::AppState;
use crate::features::community::CommunityStoreState;
use crate::features::community::core::icons;
use crate::features::community::core::prefetch::prefetch_search_projects_batch;
use crate::features::community::core::search::fetch::{
    SearchNetworkRequest, collect_hit_icon_urls, collect_hit_project_ids, spawn_search_network_task,
};
use crate::features::community::core::store::cache::{
    SEARCH_SOFT_TTL, cache_get_json_with_meta, canonical_search_cache_key,
};
use crate::infra::runtime::TokioRuntime;

/// 切换 Modrinth 项目类型并立即发起首屏检索。
pub(crate) fn switch_project_type_and_search(cx: &mut App, project_type: ProjectType) {
    let modrinth = crate::features::community::CommunityStoreGlobal::entity(cx);
    modrinth.update(cx, |s, cx| s.set_project_type(project_type, cx));
    search_projects(cx, true);
}

/// 跳转到指定分页偏移量并重新发起检索。
pub(crate) fn search_page(cx: &mut App, offset: u32) {
    let modrinth = crate::features::community::CommunityStoreGlobal::entity(cx);
    modrinth.update(cx, |s, cx| {
        s.search.offset = offset;
        cx.notify();
    });
    search_projects(cx, false);
}

fn apply_search_result_to_ui(
    cx: &mut App,
    modrinth: &Entity<CommunityStoreState>,
    seq: u64,
    res: &SearchResult,
    next_cancel: Option<CancellationToken>,
    icon_cancel: CancellationToken,
) {
    let icon_urls = collect_hit_icon_urls(&res.hits);
    let project_ids = collect_hit_project_ids(&res.hits);
    let applied = modrinth.update(cx, |s, cx| {
        if s.search.seq != seq {
            return false;
        }
        s.search.searching = false;
        s.search.cancel = next_cancel;
        s.search.total_hits = res.total_hits;
        s.search.offset = res.offset;
        s.search.hits = res.hits.clone();
        s.last_error = None;
        cx.notify();
        true
    });
    if applied {
        icons::prefetch_icons(icon_urls, icon_cancel, cx);
        prefetch_search_projects_batch(cx, project_ids);
    }
}

/// 异步搜索 Modrinth 社区资源（自动取消前次在途搜索，L1 内存热缓存优先，L2 读取移出主线程）。
pub(crate) fn search_projects(cx: &mut App, reset_offset: bool) {
    let (http_client, mirror, remote_cache, modrinth) = {
        let app = cx.global::<AppState>();
        (
            app.http_client(),
            app.mirror_provider(),
            app.remote_cache(),
            crate::features::community::CommunityStoreGlobal::entity(cx),
        )
    };
    let cancel = CancellationToken::new();
    let (query, seq, icon_cancel, l1_cache) = modrinth.update(cx, |s, cx| {
        let seq = s.cancel_search();
        let icon_cancel = s.reset_search_icon_batch();
        if reset_offset {
            s.search.offset = 0;
        }
        s.search.loaded_project_type = Some(s.search.project_type);
        s.last_error = None;
        cx.notify();
        (
            s.build_search_query(),
            seq,
            icon_cancel,
            Arc::clone(&s.prefetch.l1_cache),
        )
    });

    let cache_key = canonical_search_cache_key(&query);

    // 路径 A：主线程先查有界 L1 内存热缓存（零 SQLite、零解压、零 JSON 反序列化）
    match l1_cache.get_search(&cache_key, SEARCH_SOFT_TTL) {
        CacheLookup::Fresh(cached) => {
            apply_search_result_to_ui(cx, &modrinth, seq, &cached.value, None, icon_cancel);
            return;
        }
        CacheLookup::Stale(cached) => {
            apply_search_result_to_ui(
                cx,
                &modrinth,
                seq,
                &cached.value,
                Some(cancel.clone()),
                icon_cancel.clone(),
            );
            spawn_search_network_task(
                cx,
                SearchNetworkRequest {
                    http_client,
                    mirror,
                    remote_cache,
                    l1_cache,
                    modrinth,
                    query,
                    cache_key,
                    stale_validators: Some(cached.validators),
                    silent_revalidate: true,
                    seq,
                    cancel,
                    icon_cancel,
                },
            );
            return;
        }
        CacheLookup::Miss => {
            modrinth.update(cx, |s, cx| {
                if s.search.seq != seq {
                    return;
                }
                s.search.cancel = Some(cancel.clone());
                s.search.searching = true;
                cx.notify();
            });
        }
    }

    // 路径 B：L1 未命中，将 SQLite 读取 + Deflate 解压 + 反序列化移出 GPUI 主线程
    let Some(l2_task) = TokioRuntime::spawn(cx, async move {
        tokio::task::spawn_blocking(move || {
            let lookup = cache_get_json_with_meta::<SearchResult>(
                &remote_cache,
                &cache_key,
                SEARCH_SOFT_TTL,
            );
            (remote_cache, cache_key, lookup)
        })
        .await
    }) else {
        return;
    };

    cx.spawn(async move |cx: &mut AsyncApp| {
        let Ok(Ok((remote_cache, cache_key, lookup))) = l2_task.await else {
            return;
        };
        cx.update(|cx| {
            if modrinth.read(cx).search.seq != seq {
                return;
            }
            match lookup {
                CacheLookup::Fresh(cached) => {
                    let value = Arc::new(cached.value);
                    l1_cache.put_search(cache_key, Arc::clone(&value), cached.validators);
                    apply_search_result_to_ui(cx, &modrinth, seq, &value, None, icon_cancel);
                }
                CacheLookup::Stale(cached) => {
                    let value = Arc::new(cached.value);
                    l1_cache.put_search(
                        cache_key.clone(),
                        Arc::clone(&value),
                        cached.validators.clone(),
                    );
                    apply_search_result_to_ui(
                        cx,
                        &modrinth,
                        seq,
                        &value,
                        Some(cancel.clone()),
                        icon_cancel.clone(),
                    );
                    spawn_search_network_task(
                        cx,
                        SearchNetworkRequest {
                            http_client,
                            mirror,
                            remote_cache,
                            l1_cache,
                            modrinth,
                            query,
                            cache_key,
                            stale_validators: Some(cached.validators),
                            silent_revalidate: true,
                            seq,
                            cancel,
                            icon_cancel,
                        },
                    );
                }
                CacheLookup::Miss => {
                    spawn_search_network_task(
                        cx,
                        SearchNetworkRequest {
                            http_client,
                            mirror,
                            remote_cache,
                            l1_cache,
                            modrinth,
                            query,
                            cache_key,
                            stale_validators: None,
                            silent_revalidate: false,
                            seq,
                            cancel,
                            icon_cancel,
                        },
                    );
                }
            }
        });
    })
    .detach();
}

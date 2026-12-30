//! Modrinth 详情页已展开版本分组的前置依赖元数据按需增量补齐（L1 优先 + 后台 L2 读取 + 单事务批量写盘）。

use std::collections::HashSet;
use std::sync::Arc;

use gpui_kit::{App, AsyncApp, Entity};
use silex_content::cache::{CacheLookup, RemoteCache};
use silex_content::modrinth::{CacheValidators, ModrinthClient, ProjectDetail};
use silex_core::net::MirrorProvider;
use tokio_util::sync::CancellationToken;

use crate::app::AppState;
use crate::features::community::CommunityStoreState;
use crate::features::community::core::icons;
use crate::features::community::core::model::version_grouping::{
    VersionMcGroup, group_versions_by_mc,
};
use crate::features::community::core::store::cache::{
    PROJECT_SOFT_TTL, cache_get_json_with_meta, cache_put_projects_batch, project_cache_key,
};
use crate::features::community::core::store::l1_cache::CommunityL1Cache;
use crate::infra::runtime::TokioRuntime;

/// 仅收集当前已展开版本分组中的必要/可选前置依赖项目 ID（去重且零重算）。
pub fn collect_expanded_dependency_ids(
    groups: &[VersionMcGroup],
    expanded_groups: &HashSet<String>,
) -> Vec<String> {
    if expanded_groups.is_empty() || groups.is_empty() {
        return Vec::new();
    }
    let mut dep_ids = Vec::new();
    let mut seen = HashSet::new();
    for group in groups {
        if !expanded_groups.contains(&group.key) {
            continue;
        }
        for pid in group
            .required_dep_ids
            .iter()
            .chain(group.optional_dep_ids.iter())
        {
            if seen.insert(pid.as_str()) {
                dep_ids.push(pid.clone());
            }
        }
    }
    dep_ids
}

struct DepFetchServices {
    http_client: reqwest::Client,
    mirror: Arc<dyn MirrorProvider>,
    remote_cache: Option<Arc<RemoteCache>>,
    l1_cache: Arc<CommunityL1Cache>,
    modrinth: Entity<CommunityStoreState>,
}

impl DepFetchServices {
    fn clone_handles(&self) -> Self {
        Self {
            http_client: self.http_client.clone(),
            mirror: Arc::clone(&self.mirror),
            remote_cache: self.remote_cache.as_ref().map(Arc::clone),
            l1_cache: Arc::clone(&self.l1_cache),
            modrinth: self.modrinth.clone(),
        }
    }
}

fn clear_dep_in_flight(
    modrinth: &Entity<CommunityStoreState>,
    seq: u64,
    dep_ids: &[String],
    cx: &mut App,
) {
    modrinth.update(cx, |s, _| {
        if s.detail.seq == seq {
            for id in dep_ids {
                s.detail.dep_in_flight.remove(id);
            }
        }
    });
}

/// 在后台异步补齐指定依赖项目的元数据，单事务批量写入本地缓存并回填 L1 与当前详情页状态。
fn spawn_fetch_dependencies(
    cx: &mut App,
    services: DepFetchServices,
    dep_ids: Vec<String>,
    seq: u64,
    cancel: CancellationToken,
    icon_cancel: CancellationToken,
) {
    if dep_ids.is_empty() {
        return;
    }
    if cancel.is_cancelled() {
        clear_dep_in_flight(&services.modrinth, seq, &dep_ids, cx);
        return;
    }

    let requested_ids: Arc<[String]> = Arc::from(dep_ids);
    let ids_for_task = Arc::clone(&requested_ids);
    let DepFetchServices {
        http_client,
        mirror,
        remote_cache,
        l1_cache,
        modrinth,
    } = services;

    let Some(task) = TokioRuntime::spawn(cx, async move {
        let api = ModrinthClient::new(http_client).with_mirror_provider(mirror);
        let fetched: Vec<Arc<ProjectDetail>> = api
            .get_projects(&ids_for_task, cancel)
            .await?
            .into_iter()
            .map(Arc::new)
            .collect();
        if !fetched.is_empty() {
            for dep in &fetched {
                l1_cache.put_project(dep.id.clone(), Arc::clone(dep), CacheValidators::default());
            }
            if remote_cache.is_some() {
                let fetched = tokio::task::spawn_blocking(move || {
                    cache_put_projects_batch(&remote_cache, &fetched);
                    fetched
                })
                .await
                .unwrap_or_default();
                return Ok::<Vec<Arc<ProjectDetail>>, silex_content::ContentError>(fetched);
            }
        }
        Ok::<Vec<Arc<ProjectDetail>>, silex_content::ContentError>(fetched)
    }) else {
        clear_dep_in_flight(&modrinth, seq, &requested_ids, cx);
        return;
    };

    cx.spawn(async move |cx: &mut AsyncApp| {
        let outcome = task.await;
        cx.update(|cx| {
            let dep_icon_urls = modrinth.update(cx, |s, cx| {
                if s.detail.seq != seq {
                    return None;
                }
                for id in requested_ids.iter() {
                    s.detail.dep_in_flight.remove(id);
                }
                match outcome {
                    Ok(Ok(fetched_deps)) if !fetched_deps.is_empty() => {
                        let mut urls = Vec::with_capacity(fetched_deps.len());
                        for dep in fetched_deps {
                            if let Some(url) = &dep.icon_url {
                                urls.push(url.clone());
                            }
                            s.detail.dependency_projects.insert(dep.id.clone(), dep);
                        }
                        cx.notify();
                        Some(urls)
                    }
                    Ok(Ok(_)) => None,
                    Ok(Err(err)) if err.is_cancelled() => None,
                    Ok(Err(err)) => {
                        tracing::warn!(%err, "failed to fetch modrinth dependency metadata");
                        None
                    }
                    Err(err) => {
                        tracing::warn!(%err, "modrinth dependency metadata task failed");
                        None
                    }
                }
            });
            if let Some(urls) = dep_icon_urls
                && !urls.is_empty()
            {
                icons::prefetch_icons(urls, icon_cancel, cx);
            }
        });
    })
    .detach();
}

fn apply_cached_deps_and_fetch(
    cx: &mut App,
    services: &DepFetchServices,
    seq: u64,
    newly_cached: Vec<Arc<ProjectDetail>>,
    icon_urls: Vec<String>,
    to_fetch: Vec<String>,
) {
    if newly_cached.is_empty() && to_fetch.is_empty() {
        return;
    }
    let (cancel, icon_cancel, fetch_ids) = services.modrinth.update(cx, |s, cx| {
        if s.detail.seq != seq {
            return (None, None, Vec::new());
        }
        let mut changed = false;
        for proj in newly_cached {
            if !s.detail.dependency_projects.contains_key(&proj.id) {
                s.detail.dependency_projects.insert(proj.id.clone(), proj);
                changed = true;
            }
        }
        let mut actual_fetch = Vec::with_capacity(to_fetch.len());
        for dep_id in to_fetch {
            if s.detail.dep_in_flight.insert(dep_id.clone()) {
                actual_fetch.push(dep_id);
            }
        }
        let icon_cancel = if !icon_urls.is_empty() || !actual_fetch.is_empty() {
            Some(match &s.icons.detail_cancel {
                Some(existing) if !existing.is_cancelled() => existing.clone(),
                _ => s.reset_detail_icon_batch(),
            })
        } else {
            None
        };
        let cancel = if !actual_fetch.is_empty() {
            Some(match &s.detail.cancel {
                Some(existing) if !existing.is_cancelled() => existing.clone(),
                _ => {
                    let next = CancellationToken::new();
                    s.detail.cancel = Some(next.clone());
                    next
                }
            })
        } else {
            None
        };
        if changed {
            cx.notify();
        }
        (cancel, icon_cancel, actual_fetch)
    });

    if !fetch_ids.is_empty() {
        if !icon_urls.is_empty()
            && let Some(ref ic) = icon_cancel
        {
            icons::prefetch_icons(icon_urls, ic.clone(), cx);
        }
        if let (Some(cancel), Some(icon_cancel)) = (cancel, icon_cancel) {
            spawn_fetch_dependencies(
                cx,
                services.clone_handles(),
                fetch_ids,
                seq,
                cancel.child_token(),
                icon_cancel,
            );
        }
    } else if !icon_urls.is_empty()
        && let Some(ic) = icon_cancel
    {
        icons::prefetch_icons(icon_urls, ic, cx);
    }
}

/// 按需增量补齐当前已展开版本分组的前置依赖元数据（L1 优先直出，L2 读取与网络拉取均在后台执行）。
pub(crate) fn ensure_expanded_dependencies_loaded(cx: &mut App) {
    let (http_client, mirror, remote_cache, modrinth) = {
        let app = cx.global::<AppState>();
        (
            app.http_client(),
            app.mirror_provider(),
            app.remote_cache(),
            crate::features::community::CommunityStoreGlobal::entity(cx),
        )
    };

    let (seq, l1_cache, l1_hits, l1_icon_urls, l1_stale_fetch, l2_candidates) = {
        let s = modrinth.read(cx);
        if s.detail.selected_versions.is_empty() || s.detail.expanded_version_groups.is_empty() {
            return;
        }
        let dep_ids = if let Some(cached) = &s.detail.cached_groups {
            collect_expanded_dependency_ids(&cached.groups, &s.detail.expanded_version_groups)
        } else {
            let fallback_groups =
                group_versions_by_mc(&s.detail.selected_versions, s.search.project_type);
            collect_expanded_dependency_ids(&fallback_groups, &s.detail.expanded_version_groups)
        };
        if dep_ids.is_empty() {
            return;
        }
        let (mut l1_hits, mut l1_icon_urls, mut l1_stale_fetch, mut l2_candidates) =
            (Vec::new(), Vec::new(), Vec::new(), Vec::new());
        for dep_id in dep_ids {
            let already_loaded = s.detail.dependency_projects.contains_key(&dep_id);
            let already_in_flight = s.detail.dep_in_flight.contains(&dep_id);
            match s.prefetch.l1_cache.get_project(&dep_id, PROJECT_SOFT_TTL) {
                CacheLookup::Fresh(entry) if !already_loaded => {
                    if let Some(url) = &entry.value.icon_url {
                        l1_icon_urls.push(url.clone());
                    }
                    l1_hits.push(entry.value);
                }
                CacheLookup::Stale(entry) => {
                    if !already_loaded {
                        if let Some(url) = &entry.value.icon_url {
                            l1_icon_urls.push(url.clone());
                        }
                        l1_hits.push(entry.value);
                    }
                    if !already_in_flight {
                        l1_stale_fetch.push(dep_id);
                    }
                }
                CacheLookup::Miss if !already_loaded && !already_in_flight => {
                    l2_candidates.push(dep_id);
                }
                _ => {}
            }
        }
        (
            s.detail.seq,
            Arc::clone(&s.prefetch.l1_cache),
            l1_hits,
            l1_icon_urls,
            l1_stale_fetch,
            l2_candidates,
        )
    };

    let services = DepFetchServices {
        http_client,
        mirror,
        remote_cache: remote_cache.as_ref().map(Arc::clone),
        l1_cache: Arc::clone(&l1_cache),
        modrinth,
    };

    apply_cached_deps_and_fetch(cx, &services, seq, l1_hits, l1_icon_urls, l1_stale_fetch);
    if l2_candidates.is_empty() {
        return;
    }

    // L1 未命中的依赖项在后台 spawn_blocking 查询 SQLite，避免阻塞 GPUI 主线程
    let Some(l2_task) = TokioRuntime::spawn(cx, async move {
        tokio::task::spawn_blocking(move || {
            let mut cached = Vec::new();
            let mut icon_urls = Vec::new();
            let mut to_fetch = Vec::new();
            for dep_id in l2_candidates {
                match cache_get_json_with_meta::<ProjectDetail>(
                    &remote_cache,
                    &project_cache_key(&dep_id),
                    PROJECT_SOFT_TTL,
                ) {
                    CacheLookup::Fresh(entry) => {
                        let arc = Arc::new(entry.value);
                        l1_cache.put_project(dep_id, Arc::clone(&arc), entry.validators);
                        if let Some(url) = &arc.icon_url {
                            icon_urls.push(url.clone());
                        }
                        cached.push(arc);
                    }
                    CacheLookup::Stale(entry) => {
                        let arc = Arc::new(entry.value);
                        l1_cache.put_project(dep_id.clone(), Arc::clone(&arc), entry.validators);
                        if let Some(url) = &arc.icon_url {
                            icon_urls.push(url.clone());
                        }
                        cached.push(arc);
                        to_fetch.push(dep_id);
                    }
                    CacheLookup::Miss => to_fetch.push(dep_id),
                }
            }
            (cached, icon_urls, to_fetch)
        })
        .await
    }) else {
        return;
    };

    cx.spawn(async move |cx: &mut AsyncApp| {
        let Ok(Ok((newly_cached, icon_urls, to_fetch))) = l2_task.await else {
            return;
        };
        cx.update(|cx| {
            apply_cached_deps_and_fetch(cx, &services, seq, newly_cached, icon_urls, to_fetch);
        });
    })
    .detach();
}

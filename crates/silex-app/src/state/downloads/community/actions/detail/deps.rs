//! Modrinth 详情页已展开版本分组的前置依赖元数据按需增量补齐。

use std::collections::HashSet;
use std::sync::Arc;

use gpui_kit::{App, AsyncApp, Entity};
use silex_content::cache::{CacheLookup, RemoteCache};
use silex_content::modrinth::{ModrinthClient, ProjectDetail};
use silex_core::net::MirrorProvider;
use tokio_util::sync::CancellationToken;

use crate::runtime::TokioRuntime;
use crate::state::AppState;
use crate::state::downloads::community::CommunityStoreState;
use crate::state::downloads::community::actions::cache::{
    PROJECT_CACHE_CATEGORY, PROJECT_SOFT_TTL, cache_get_json, cache_put_json, project_cache_key,
};
use crate::state::downloads::community::icons;
use crate::state::downloads::community::version_grouping::{VersionMcGroup, group_versions_by_mc};

/// 仅收集当前已展开版本分组中的必要/可选前置依赖项目 ID（去重且零重算）。
pub(super) fn collect_expanded_dependency_ids(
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

struct FetchDependenciesRequest {
    http_client: reqwest::Client,
    mirror: Arc<dyn MirrorProvider>,
    remote_cache: Option<Arc<RemoteCache>>,
    modrinth: Entity<CommunityStoreState>,
    dep_ids: Vec<String>,
    seq: u64,
    cancel: CancellationToken,
    icon_cancel: CancellationToken,
}

fn clear_dep_in_flight(
    modrinth: &Entity<CommunityStoreState>,
    seq: u64,
    dep_ids: &[String],
    cx: &mut App,
) {
    modrinth.update(cx, |s, _| {
        if s.detail_seq == seq {
            for id in dep_ids {
                s.dep_in_flight.remove(id);
            }
        }
    });
}

/// 在后台异步补齐指定依赖项目的元数据，写入本地缓存并合并到当前详情页状态。
fn spawn_fetch_dependencies(cx: &mut App, req: FetchDependenciesRequest) {
    let FetchDependenciesRequest {
        http_client,
        mirror,
        remote_cache,
        modrinth,
        dep_ids,
        seq,
        cancel,
        icon_cancel,
    } = req;
    if dep_ids.is_empty() {
        return;
    }
    if cancel.is_cancelled() {
        clear_dep_in_flight(&modrinth, seq, &dep_ids, cx);
        return;
    }

    let requested_ids = dep_ids.clone();
    let Some(task) = TokioRuntime::spawn(cx, async move {
        let api = ModrinthClient::new(http_client).with_mirror_provider(mirror);
        let fetched = api.get_projects(&dep_ids, cancel).await?;
        for dep in &fetched {
            cache_put_json(
                &remote_cache,
                &project_cache_key(&dep.id),
                PROJECT_CACHE_CATEGORY,
                dep,
            );
        }
        Ok::<Vec<ProjectDetail>, silex_content::ContentError>(fetched)
    }) else {
        clear_dep_in_flight(&modrinth, seq, &requested_ids, cx);
        return;
    };

    cx.spawn(async move |cx: &mut AsyncApp| {
        let outcome = task.await;
        cx.update(|cx| {
            let dep_icon_urls = modrinth.update(cx, |s, cx| {
                if s.detail_seq != seq {
                    return None;
                }
                for id in &requested_ids {
                    s.dep_in_flight.remove(id);
                }
                match outcome {
                    Ok(Ok(fetched_deps)) => {
                        if fetched_deps.is_empty() {
                            return None;
                        }
                        let mut urls = Vec::with_capacity(fetched_deps.len());
                        for dep in fetched_deps {
                            if let Some(url) = &dep.icon_url {
                                urls.push(url.clone());
                            }
                            s.dependency_projects.insert(dep.id.clone(), Arc::new(dep));
                        }
                        cx.notify();
                        Some(urls)
                    }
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

/// 按需增量补齐当前已展开版本分组的前置依赖元数据（缓存命中立即展示，缺失或过期项去重后异步拉取）。
pub(crate) fn ensure_expanded_dependencies_loaded(cx: &mut App) {
    let (http_client, mirror, remote_cache, modrinth) = {
        let app = cx.global::<AppState>();
        (
            app.http_client(),
            app.mirror_provider(),
            app.remote_cache(),
            app.community.clone(),
        )
    };

    let (dep_ids, seq, existing_deps, in_flight) = {
        let s = modrinth.read(cx);
        if s.selected_versions.is_empty() || s.expanded_version_groups.is_empty() {
            return;
        }
        let dep_ids = if let Some(cached) = &s.cached_detail_groups {
            collect_expanded_dependency_ids(&cached.groups, &s.expanded_version_groups)
        } else {
            let fallback_groups = group_versions_by_mc(&s.selected_versions, s.project_type);
            collect_expanded_dependency_ids(&fallback_groups, &s.expanded_version_groups)
        };
        if dep_ids.is_empty() {
            return;
        }
        (
            dep_ids,
            s.detail_seq,
            s.dependency_projects
                .keys()
                .cloned()
                .collect::<HashSet<_>>(),
            s.dep_in_flight.clone(),
        )
    };

    let mut newly_cached: Vec<ProjectDetail> = Vec::new();
    let mut to_fetch: Vec<String> = Vec::new();
    let mut icon_urls: Vec<String> = Vec::new();

    for dep_id in dep_ids {
        let already_loaded = existing_deps.contains(&dep_id);
        let already_in_flight = in_flight.contains(&dep_id);

        match cache_get_json::<ProjectDetail>(
            &remote_cache,
            &project_cache_key(&dep_id),
            PROJECT_SOFT_TTL,
        ) {
            CacheLookup::Fresh(proj) => {
                if !already_loaded {
                    if let Some(url) = &proj.icon_url {
                        icon_urls.push(url.clone());
                    }
                    newly_cached.push(proj);
                }
            }
            CacheLookup::Stale(proj) => {
                if !already_loaded {
                    if let Some(url) = &proj.icon_url {
                        icon_urls.push(url.clone());
                    }
                    newly_cached.push(proj);
                }
                if !already_in_flight {
                    to_fetch.push(dep_id);
                }
            }
            CacheLookup::Miss => {
                if !already_loaded && !already_in_flight {
                    to_fetch.push(dep_id);
                }
            }
        }
    }

    if newly_cached.is_empty() && to_fetch.is_empty() {
        return;
    }

    let (cancel, icon_cancel, fetch_ids) = modrinth.update(cx, |s, cx| {
        if s.detail_seq != seq {
            return (None, None, Vec::new());
        }
        let mut changed = false;
        for proj in newly_cached {
            if !s.dependency_projects.contains_key(&proj.id) {
                s.dependency_projects
                    .insert(proj.id.clone(), Arc::new(proj));
                changed = true;
            }
        }
        let mut actual_fetch = Vec::with_capacity(to_fetch.len());
        for dep_id in to_fetch {
            if s.dep_in_flight.insert(dep_id.clone()) {
                actual_fetch.push(dep_id);
            }
        }
        let icon_cancel = if !icon_urls.is_empty() || !actual_fetch.is_empty() {
            Some(match &s.detail_icon_cancel {
                Some(existing) if !existing.is_cancelled() => existing.clone(),
                _ => s.reset_detail_icon_batch(),
            })
        } else {
            None
        };
        let cancel = if !actual_fetch.is_empty() {
            Some(match &s.detail_cancel {
                Some(existing) if !existing.is_cancelled() => existing.clone(),
                _ => {
                    let next = CancellationToken::new();
                    s.detail_cancel = Some(next.clone());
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

    if !icon_urls.is_empty()
        && let Some(ref ic) = icon_cancel
    {
        icons::prefetch_icons(icon_urls, ic.clone(), cx);
    }

    if !fetch_ids.is_empty()
        && let (Some(cancel), Some(icon_cancel)) = (cancel, icon_cancel)
    {
        spawn_fetch_dependencies(
            cx,
            FetchDependenciesRequest {
                http_client,
                mirror,
                remote_cache,
                modrinth,
                dep_ids: fetch_ids,
                seq,
                cancel: cancel.child_token(),
                icon_cancel,
            },
        );
    }
}

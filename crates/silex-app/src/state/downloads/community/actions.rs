//! Modrinth 搜索、分页、项目详情与前置依赖预检异步动作（接入共享客户端、镜像回退与 SWR 本地缓存）。

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::Duration;

use gpui_kit::{App, AsyncApp, Context, Entity};
use silex_content::cache::{CacheLookup, RemoteCache, url_hash};
use silex_content::modrinth::{
    DependencyType, ListVersionsQuery, ModrinthClient, ProjectDetail, ProjectType, ProjectVersion,
    SearchHit, SearchQuery, SearchResult,
};
use tokio_util::sync::CancellationToken;

use crate::runtime::TokioRuntime;
use crate::state::AppState;
use crate::state::downloads::community::CommunityStoreState;
use crate::state::downloads::community::helpers::{
    group_versions_by_mc, instance_loader_slug, prioritize_groups_for_target,
};
use crate::state::downloads::community::icons;
use crate::state::instances::InstanceStoreState;

const SEARCH_CACHE_CATEGORY: &str = "modrinth:search";
const PROJECT_CACHE_CATEGORY: &str = "modrinth:project";
const VERSIONS_CACHE_CATEGORY: &str = "modrinth:versions";

const SEARCH_SOFT_TTL: Duration = Duration::from_secs(10 * 60);
const PROJECT_SOFT_TTL: Duration = Duration::from_secs(60 * 60);
const VERSIONS_SOFT_TTL: Duration = Duration::from_secs(30 * 60);

/// 构建确定性规范化 Modrinth 搜索缓存键：`modrinth:search:<sha256>`。
fn canonical_search_cache_key(query: &SearchQuery) -> String {
    let q = query.query.as_deref().map(str::trim).unwrap_or("");
    let project_type = query.project_type.map(|t| t.as_str()).unwrap_or("");

    let mut game_versions: Vec<&str> = query
        .game_versions
        .iter()
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .collect();
    game_versions.sort_unstable();
    game_versions.dedup();

    let mut loaders: Vec<String> = query
        .loaders
        .iter()
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| !s.is_empty())
        .collect();
    loaders.sort_unstable();
    loaders.dedup();

    let mut categories: Vec<&str> = query
        .categories
        .iter()
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .collect();
    categories.sort_unstable();
    categories.dedup();

    let mut extra_facets: Vec<Vec<&str>> = query
        .extra_facets
        .iter()
        .map(|group| {
            let mut cleaned: Vec<&str> = group
                .iter()
                .map(|s| s.trim())
                .filter(|s| !s.is_empty())
                .collect();
            cleaned.sort_unstable();
            cleaned.dedup();
            cleaned
        })
        .filter(|g| !g.is_empty())
        .collect();
    extra_facets.sort();
    extra_facets.dedup();

    let canonical = format!(
        "q={q}\npt={project_type}\ngv={}\nld={}\ncat={}\nef={extra_facets:?}\nidx={}\noff={}\nlim={}",
        game_versions.join(","),
        loaders.join(","),
        categories.join(","),
        query.index.as_str(),
        query.offset,
        query.effective_limit(),
    );
    format!("modrinth:search:{}", url_hash(&canonical))
}

fn project_cache_key(project_id: &str) -> String {
    format!("modrinth:project:{project_id}")
}

fn versions_cache_key(project_id: &str) -> String {
    format!("modrinth:versions:{project_id}")
}

fn collect_hit_icon_urls(hits: &[SearchHit]) -> Vec<String> {
    hits.iter().filter_map(|h| h.icon_url.clone()).collect()
}

fn collect_detail_icon_urls(
    detail: &ProjectDetail,
    dep_projects: &HashMap<String, ProjectDetail>,
) -> Vec<String> {
    let mut urls = Vec::with_capacity(dep_projects.len() + 1);
    if let Some(url) = &detail.icon_url {
        urls.push(url.clone());
    }
    for dep in dep_projects.values() {
        if let Some(url) = &dep.icon_url {
            urls.push(url.clone());
        }
    }
    urls
}

fn collect_dependency_ids(versions: &[ProjectVersion]) -> Vec<String> {
    let mut dep_ids = Vec::new();
    let mut seen = HashSet::new();
    for ver in versions {
        for dep in &ver.dependencies {
            if matches!(
                dep.dependency_type,
                DependencyType::Required | DependencyType::Optional
            ) && let Some(pid) = dep
                .project_id
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                && seen.insert(pid.to_owned())
            {
                dep_ids.push(pid.to_owned());
            }
        }
    }
    dep_ids
}

fn cache_put_json<T: serde::Serialize>(
    cache: &Option<Arc<RemoteCache>>,
    key: &str,
    category: &str,
    value: &T,
) {
    if let Some(cache) = cache
        && let Ok(payload) = serde_json::to_string(value)
        && let Err(err) = cache.put_metadata(key, category, &payload, None, None)
    {
        tracing::warn!(%err, key, "failed to write modrinth metadata to remote_cache");
    }
}

fn cache_get_json<T: serde::de::DeserializeOwned>(
    cache: &Option<Arc<RemoteCache>>,
    key: &str,
    soft_ttl: Duration,
) -> CacheLookup<T> {
    let Some(cache) = cache else {
        return CacheLookup::Miss;
    };
    let Ok(lookup) = cache.get_metadata(key, soft_ttl) else {
        return CacheLookup::Miss;
    };
    match lookup {
        CacheLookup::Fresh(entry) => serde_json::from_str::<T>(&entry.payload)
            .map(CacheLookup::Fresh)
            .unwrap_or(CacheLookup::Miss),
        CacheLookup::Stale(entry) => serde_json::from_str::<T>(&entry.payload)
            .map(CacheLookup::Stale)
            .unwrap_or(CacheLookup::Miss),
        CacheLookup::Miss => CacheLookup::Miss,
    }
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
        if let Some(prev) = s.search_cancel.take() {
            prev.cancel();
        }
        let icon_cancel = s.reset_search_icon_batch();
        if reset_offset {
            s.offset = 0;
        }
        s.search_seq = s.search_seq.wrapping_add(1);
        let seq = s.search_seq;
        s.loaded_project_type = Some(s.project_type);
        s.last_error = None;
        cx.notify();
        (s.build_search_query(), seq, icon_cancel)
    });

    let cache_key = canonical_search_cache_key(&query);
    let mut silent_revalidate = false;

    match cache_get_json::<SearchResult>(&remote_cache, &cache_key, SEARCH_SOFT_TTL) {
        CacheLookup::Fresh(res) => {
            let icon_urls = collect_hit_icon_urls(&res.hits);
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
            return;
        }
        CacheLookup::Stale(res) => {
            let icon_urls = collect_hit_icon_urls(&res.hits);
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
        let res = api.search(&query, cancel).await?;
        cache_put_json(&remote_cache, &cache_key, SEARCH_CACHE_CATEGORY, &res);
        Ok::<_, silex_content::ContentError>(res)
    }) else {
        return;
    };

    cx.spawn(async move |cx: &mut AsyncApp| {
        let outcome = task.await;
        cx.update(|cx| {
            let prefetch_urls = modrinth.update(cx, |s, cx| {
                if s.search_seq != seq {
                    return None;
                }
                if !silent_revalidate {
                    s.searching = false;
                }
                s.search_cancel = None;
                let mut urls = None;
                match outcome {
                    Ok(Ok(res)) => {
                        urls = Some(collect_hit_icon_urls(&res.hits));
                        s.total_hits = res.total_hits;
                        s.offset = res.offset;
                        s.hits = res.hits;
                        s.last_error = None;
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
                cx.notify();
                urls
            });
            if let Some(urls) = prefetch_urls {
                icons::prefetch_icons(urls, icon_cancel, cx);
            }
        });
    })
    .detach();
}

/// 将项目详情、版本列表与前置依赖写入状态实体并自动展开匹配的版本分组。
#[allow(clippy::too_many_arguments)]
fn apply_project_detail_to_store(
    s: &mut CommunityStoreState,
    instances: &Entity<InstanceStoreState>,
    project_type: ProjectType,
    preferred_mc: &Option<String>,
    preferred_loader: &Option<String>,
    detail: ProjectDetail,
    versions: Vec<ProjectVersion>,
    dep_projects: HashMap<String, ProjectDetail>,
    preserve_expanded: bool,
    cx: &mut Context<CommunityStoreState>,
) {
    if !preserve_expanded || s.expanded_version_groups.is_empty() {
        let (target_mc, target_loader) = if project_type == ProjectType::Modpack {
            (preferred_mc.clone(), preferred_loader.clone())
        } else {
            let ver_store = instances.read(cx);
            let target_inst = s
                .target_instance_id
                .as_deref()
                .and_then(|id| ver_store.instances.iter().find(|i| i.manifest.id == id))
                .or_else(|| ver_store.active_instance());
            match target_inst {
                Some(inst) => (
                    Some(inst.manifest.mc_version.clone()),
                    instance_loader_slug(inst.manifest.loader.kind).map(str::to_owned),
                ),
                None => (preferred_mc.clone(), preferred_loader.clone()),
            }
        };
        let mut groups = group_versions_by_mc(&versions, project_type);
        prioritize_groups_for_target(
            &mut groups,
            project_type,
            target_mc.as_deref(),
            target_loader.as_deref(),
        );
        let auto_expand = groups.first().map(|g| g.key.clone());
        s.expanded_version_groups.clear();
        if let Some(key) = auto_expand {
            s.expanded_version_groups.insert(key);
        }
    }

    s.dependency_projects = dep_projects;
    s.selected_project = Some(detail);
    s.selected_versions = versions;
    s.last_error = None;
}

/// 从本地缓存解析依赖项目，返回 `(已命中依赖映射, 需要网络拉取或刷新的依赖 ID 列表)`。
fn lookup_cached_dependencies(
    remote_cache: &Option<Arc<RemoteCache>>,
    versions: &[ProjectVersion],
) -> (HashMap<String, ProjectDetail>, Vec<String>) {
    let dep_ids = collect_dependency_ids(versions);
    let mut cached = HashMap::new();
    let mut to_fetch = Vec::new();
    for dep_id in dep_ids {
        match cache_get_json::<ProjectDetail>(
            remote_cache,
            &project_cache_key(&dep_id),
            PROJECT_SOFT_TTL,
        ) {
            CacheLookup::Fresh(proj) => {
                cached.insert(proj.id.clone(), proj);
            }
            CacheLookup::Stale(proj) => {
                cached.insert(proj.id.clone(), proj);
                to_fetch.push(dep_id);
            }
            CacheLookup::Miss => {
                to_fetch.push(dep_id);
            }
        }
    }
    (cached, to_fetch)
}

/// 打开指定项目的详情与全量版本列表（按 MC 版本分组，启用 SWR 本地缓存与镜像回退）。
pub(crate) fn open_project_detail(cx: &mut App, project_id: String) {
    let (http_client, mirror, remote_cache, modrinth, instances) = {
        let app = cx.global::<AppState>();
        (
            app.http_client(),
            app.mirror_provider(),
            app.remote_cache(),
            app.community.clone(),
            app.instances.clone(),
        )
    };
    let cancel = CancellationToken::new();
    let (preferred_mc, preferred_loader, project_type, seq, icon_cancel) =
        modrinth.update(cx, |s, cx| {
            if let Some(prev) = s.detail_cancel.take() {
                prev.cancel();
            }
            let icon_cancel = s.reset_detail_icon_batch();
            s.detail_seq = s.detail_seq.wrapping_add(1);
            let seq = s.detail_seq;
            s.detail_cancel = Some(cancel.clone());
            s.detail_loading = true;
            s.selected_project = None;
            s.selected_versions.clear();
            s.dependency_projects.clear();
            s.expanded_version_groups.clear();
            s.dep_section_overrides.clear();
            s.detail_version_filter = super::DetailVersionFilter::All;
            s.dependency_plan = None;
            s.planned_version_id = None;
            s.last_error = None;
            cx.notify();
            (
                s.game_version.clone(),
                s.loader.clone(),
                s.project_type,
                seq,
                icon_cancel,
            )
        });

    let proj_key = project_cache_key(&project_id);
    let vers_key = versions_cache_key(&project_id);

    let proj_lookup = cache_get_json::<ProjectDetail>(&remote_cache, &proj_key, PROJECT_SOFT_TTL);
    let vers_lookup =
        cache_get_json::<Vec<ProjectVersion>>(&remote_cache, &vers_key, VERSIONS_SOFT_TTL);

    let proj_fresh = proj_lookup.is_fresh();
    let vers_fresh = vers_lookup.is_fresh();
    let cached_proj = proj_lookup.into_value();
    let cached_vers = vers_lookup.into_value();

    let mut silent_revalidate = false;

    if let (Some(detail), Some(versions)) = (cached_proj.clone(), cached_vers.clone()) {
        let (cached_deps, deps_to_fetch) = lookup_cached_dependencies(&remote_cache, &versions);
        let all_fresh = proj_fresh && vers_fresh && deps_to_fetch.is_empty();
        let icon_urls = collect_detail_icon_urls(&detail, &cached_deps);

        modrinth.update(cx, |s, cx| {
            if s.detail_seq != seq {
                return;
            }
            s.detail_loading = false;
            if all_fresh {
                s.detail_cancel = None;
            }
            apply_project_detail_to_store(
                s,
                &instances,
                project_type,
                &preferred_mc,
                &preferred_loader,
                detail,
                versions,
                cached_deps,
                false,
                cx,
            );
            cx.notify();
        });
        icons::prefetch_icons(icon_urls, icon_cancel.clone(), cx);

        if all_fresh {
            return;
        }
        silent_revalidate = true;
    }

    let Some(task) = TokioRuntime::spawn(cx, async move {
        let api = ModrinthClient::new(http_client).with_mirror_provider(mirror);

        let detail = if proj_fresh && let Some(cached) = cached_proj {
            cached
        } else {
            let fetched = api.get_project(&project_id, cancel.clone()).await?;
            cache_put_json(&remote_cache, &proj_key, PROJECT_CACHE_CATEGORY, &fetched);
            if fetched.id != project_id {
                cache_put_json(
                    &remote_cache,
                    &project_cache_key(&fetched.id),
                    PROJECT_CACHE_CATEGORY,
                    &fetched,
                );
            }
            fetched
        };

        let versions = if vers_fresh && let Some(cached) = cached_vers {
            cached
        } else {
            let fetched = api
                .list_project_versions(&project_id, &ListVersionsQuery::default(), cancel.clone())
                .await?;
            cache_put_json(&remote_cache, &vers_key, VERSIONS_CACHE_CATEGORY, &fetched);
            fetched
        };

        let (mut dep_map, deps_to_fetch) = lookup_cached_dependencies(&remote_cache, &versions);
        if !deps_to_fetch.is_empty() {
            let fetched_deps = api
                .get_projects(&deps_to_fetch, cancel)
                .await
                .unwrap_or_default();
            for dep in fetched_deps {
                cache_put_json(
                    &remote_cache,
                    &project_cache_key(&dep.id),
                    PROJECT_CACHE_CATEGORY,
                    &dep,
                );
                dep_map.insert(dep.id.clone(), dep);
            }
        }

        Ok::<_, silex_content::ContentError>((detail, versions, dep_map))
    }) else {
        return;
    };

    cx.spawn(async move |cx: &mut AsyncApp| {
        let outcome = task.await;
        cx.update(|cx| {
            let prefetch_urls = modrinth.update(cx, |s, cx| {
                if s.detail_seq != seq {
                    return None;
                }
                if !silent_revalidate {
                    s.detail_loading = false;
                }
                s.detail_cancel = None;
                let mut urls = None;
                match outcome {
                    Ok(Ok((detail, versions, dep_map))) => {
                        urls = Some(collect_detail_icon_urls(&detail, &dep_map));
                        apply_project_detail_to_store(
                            s,
                            &instances,
                            project_type,
                            &preferred_mc,
                            &preferred_loader,
                            detail,
                            versions,
                            dep_map,
                            silent_revalidate,
                            cx,
                        );
                    }
                    Ok(Err(err)) if err.is_cancelled() => {}
                    Ok(Err(err)) => {
                        if silent_revalidate {
                            tracing::warn!(%err, "silent modrinth detail revalidation failed, keeping cached detail");
                        } else {
                            s.last_error = Some(err.to_string());
                        }
                    }
                    Err(err) => {
                        if silent_revalidate {
                            tracing::warn!(%err, "silent modrinth detail revalidation task failed, keeping cached detail");
                        } else {
                            s.last_error = Some(err.to_string());
                        }
                    }
                }
                cx.notify();
                urls
            });
            if let Some(urls) = prefetch_urls {
                icons::prefetch_icons(urls, icon_cancel, cx);
            }
        });
    })
    .detach();
}

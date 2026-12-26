//! Modrinth 项目详情、版本列表与前置依赖元数据异步拉取动作。

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use gpui_kit::{App, AsyncApp, Context, Entity};
use silex_content::cache::{CacheLookup, RemoteCache};
use silex_content::modrinth::{
    DependencyType, ListVersionsQuery, ModrinthClient, ProjectDetail, ProjectType, ProjectVersion,
};
use silex_core::net::MirrorProvider;
use tokio_util::sync::CancellationToken;

use crate::runtime::TokioRuntime;
use crate::state::AppState;
use crate::state::downloads::community::CommunityStoreState;
use crate::state::downloads::community::actions::cache::{
    PROJECT_CACHE_CATEGORY, PROJECT_SOFT_TTL, VERSIONS_CACHE_CATEGORY, VERSIONS_SOFT_TTL,
    cache_get_json, cache_put_json, project_cache_key, versions_cache_key,
};
use crate::state::downloads::community::icons;
use crate::state::downloads::community::target::instance_loader_slug;
use crate::state::downloads::community::version_grouping::{
    group_versions_by_mc, prioritize_groups_for_target,
};
use crate::state::instances::InstanceStoreState;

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

struct ProjectBundleRequest {
    http_client: reqwest::Client,
    mirror: Arc<dyn MirrorProvider>,
    remote_cache: Option<Arc<RemoteCache>>,
    project_id: String,
    proj_key: String,
    vers_key: String,
    cached_proj: Option<ProjectDetail>,
    cached_vers: Option<Vec<ProjectVersion>>,
    cancel: CancellationToken,
}

async fn fetch_project_bundle(
    req: ProjectBundleRequest,
) -> silex_content::Result<(
    ProjectDetail,
    Vec<ProjectVersion>,
    HashMap<String, ProjectDetail>,
)> {
    let ProjectBundleRequest {
        http_client,
        mirror,
        remote_cache,
        project_id,
        proj_key,
        vers_key,
        cached_proj,
        cached_vers,
        cancel,
    } = req;
    let api = ModrinthClient::new(http_client).with_mirror_provider(mirror);

    let detail = match cached_proj {
        Some(cached) => cached,
        None => {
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
        }
    };

    let versions = match cached_vers {
        Some(cached) => cached,
        None => {
            let fetched = api
                .list_project_versions(&project_id, &ListVersionsQuery::default(), cancel.clone())
                .await?;
            cache_put_json(&remote_cache, &vers_key, VERSIONS_CACHE_CATEGORY, &fetched);
            fetched
        }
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

    Ok((detail, versions, dep_map))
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
            let seq = s.cancel_detail();
            let icon_cancel = s.reset_detail_icon_batch();
            s.detail_cancel = Some(cancel.clone());
            s.reset_detail_fields();
            s.detail_loading = true;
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

    let proj_for_bg = if proj_fresh { cached_proj } else { None };
    let vers_for_bg = if vers_fresh { cached_vers } else { None };
    let Some(task) = TokioRuntime::spawn(cx, async move {
        fetch_project_bundle(ProjectBundleRequest {
            http_client,
            mirror,
            remote_cache,
            project_id,
            proj_key,
            vers_key,
            cached_proj: proj_for_bg,
            cached_vers: vers_for_bg,
            cancel,
        })
        .await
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

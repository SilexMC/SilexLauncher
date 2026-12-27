//! Modrinth 项目详情、版本列表与前置依赖元数据异步拉取动作。

use std::collections::HashSet;
use std::sync::Arc;

use gpui_kit::{App, AsyncApp, Context, Entity};
use silex_content::cache::{CacheLookup, RemoteCache};
use silex_content::modrinth::{
    CacheValidators, ConditionalResponse, ListVersionsQuery, ModrinthClient, ProjectDetail,
    ProjectType, ProjectVersion, SearchHit,
};
use silex_core::net::MirrorProvider;
use tokio_util::sync::CancellationToken;

use crate::runtime::TokioRuntime;
use crate::state::AppState;
use crate::state::downloads::community::CommunityStoreState;
use crate::state::downloads::community::actions::cache::{
    CachedJson, PROJECT_CACHE_CATEGORY, PROJECT_SOFT_TTL, VERSIONS_CACHE_CATEGORY,
    VERSIONS_SOFT_TTL, cache_get_json, cache_get_json_with_meta, cache_put_json,
    cache_put_json_with_validators, cache_touch_revalidated, project_cache_key, versions_cache_key,
};
use crate::state::downloads::community::actions::prefetch::{
    PrefetchBundleOutcome, wait_for_prefetch,
};
use crate::state::downloads::community::icons;
use crate::state::downloads::community::target::instance_loader_slug;
use crate::state::downloads::community::version_grouping::{
    group_versions_by_mc, prioritize_groups_for_target,
};
use crate::state::instances::InstanceStoreState;

/// 仅收集当前已展开版本分组中的必要/可选前置依赖项目 ID（去重且忽略空白 ID）。
fn collect_expanded_dependency_ids(
    versions: &[ProjectVersion],
    project_type: ProjectType,
    expanded_groups: &HashSet<String>,
) -> Vec<String> {
    if expanded_groups.is_empty() || versions.is_empty() {
        return Vec::new();
    }
    let groups = group_versions_by_mc(versions, project_type);
    let mut dep_ids = Vec::new();
    let mut seen = HashSet::new();
    for group in groups {
        if !expanded_groups.contains(&group.key) {
            continue;
        }
        for pid in group
            .required_dep_ids
            .into_iter()
            .chain(group.optional_dep_ids)
        {
            if seen.insert(pid.clone()) {
                dep_ids.push(pid);
            }
        }
    }
    dep_ids
}

/// 将项目详情与版本列表写入状态实体并自动展开匹配的版本分组。
#[allow(clippy::too_many_arguments)]
fn apply_project_detail_to_store(
    s: &mut CommunityStoreState,
    instances: &Entity<InstanceStoreState>,
    project_type: ProjectType,
    preferred_mc: &Option<String>,
    preferred_loader: &Option<String>,
    detail: ProjectDetail,
    versions: Vec<ProjectVersion>,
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

    s.selected_project = Some(detail);
    s.selected_versions = versions;
    s.last_error = None;
}

pub(super) enum CachedSlot<T> {
    Fresh(T),
    Stale(CachedJson<T>),
    Miss,
}

impl<T> From<CacheLookup<CachedJson<T>>> for CachedSlot<T> {
    fn from(lookup: CacheLookup<CachedJson<T>>) -> Self {
        match lookup {
            CacheLookup::Fresh(cached) => Self::Fresh(cached.value),
            CacheLookup::Stale(cached) => Self::Stale(cached),
            CacheLookup::Miss => Self::Miss,
        }
    }
}

fn optimistic_detail_from_hit(hit: &SearchHit) -> ProjectDetail {
    let categories = if hit.display_categories.is_empty() {
        hit.categories.clone()
    } else {
        hit.display_categories.clone()
    };
    ProjectDetail {
        id: hit.project_id.clone(),
        slug: hit.slug.clone(),
        project_type: hit.project_type,
        title: hit.title.clone(),
        description: hit.description.clone(),
        categories,
        game_versions: hit.versions.clone(),
        downloads: hit.downloads,
        followers: hit.follows,
        icon_url: hit.icon_url.clone(),
        client_side: hit.client_side.clone(),
        server_side: hit.server_side.clone(),
        published: hit.date_created.clone(),
        updated: hit.date_modified.clone(),
        ..ProjectDetail::default()
    }
}

fn find_optimistic_detail(s: &CommunityStoreState, project_id: &str) -> Option<ProjectDetail> {
    if let Some(hit) = s
        .hits
        .iter()
        .find(|h| h.project_id == project_id || h.slug == project_id)
    {
        return Some(optimistic_detail_from_hit(hit));
    }
    s.dependency_projects.get(project_id).cloned().or_else(|| {
        s.dependency_projects
            .values()
            .find(|dep| dep.id == project_id || dep.slug == project_id)
            .cloned()
    })
}

pub(super) struct ProjectBundleRequest {
    pub(super) http_client: reqwest::Client,
    pub(super) mirror: Arc<dyn MirrorProvider>,
    pub(super) remote_cache: Option<Arc<RemoteCache>>,
    pub(super) project_id: String,
    pub(super) proj_key: String,
    pub(super) vers_key: String,
    pub(super) proj_slot: CachedSlot<ProjectDetail>,
    pub(super) vers_slot: CachedSlot<Vec<ProjectVersion>>,
    pub(super) cancel: CancellationToken,
}

pub(super) struct ProjectBundleResult {
    pub(super) detail: ProjectDetail,
    pub(super) versions: Vec<ProjectVersion>,
    pub(super) any_changed: bool,
}

async fn fetch_project_detail(
    api: &ModrinthClient,
    remote_cache: &Option<Arc<RemoteCache>>,
    project_id: &str,
    proj_key: &str,
    proj_slot: CachedSlot<ProjectDetail>,
    cancel: CancellationToken,
) -> silex_content::Result<(ProjectDetail, bool)> {
    match proj_slot {
        CachedSlot::Fresh(cached) => Ok((cached, false)),
        CachedSlot::Stale(stale) => match api
            .get_project_conditional(project_id, Some(&stale.validators), cancel)
            .await?
        {
            ConditionalResponse::NotModified {
                etag,
                last_modified,
            } => {
                cache_touch_revalidated(
                    remote_cache,
                    proj_key,
                    etag.as_deref(),
                    last_modified.as_deref(),
                );
                if stale.value.id != project_id {
                    cache_touch_revalidated(
                        remote_cache,
                        &project_cache_key(&stale.value.id),
                        etag.as_deref(),
                        last_modified.as_deref(),
                    );
                }
                Ok((stale.value, false))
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
                    remote_cache,
                    proj_key,
                    PROJECT_CACHE_CATEGORY,
                    &value,
                    &validators,
                );
                if value.id != project_id {
                    cache_put_json_with_validators(
                        remote_cache,
                        &project_cache_key(&value.id),
                        PROJECT_CACHE_CATEGORY,
                        &value,
                        &validators,
                    );
                }
                Ok((value, true))
            }
        },
        CachedSlot::Miss => match api
            .get_project_conditional(project_id, None, cancel)
            .await?
        {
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
                    remote_cache,
                    proj_key,
                    PROJECT_CACHE_CATEGORY,
                    &value,
                    &validators,
                );
                if value.id != project_id {
                    cache_put_json_with_validators(
                        remote_cache,
                        &project_cache_key(&value.id),
                        PROJECT_CACHE_CATEGORY,
                        &value,
                        &validators,
                    );
                }
                Ok((value, true))
            }
            ConditionalResponse::NotModified { .. } => {
                Err(silex_content::ContentError::ModrinthApi {
                    status: Some(304),
                    url: project_id.to_owned(),
                    detail: "unexpected 304 Not Modified without cached project".to_owned(),
                })
            }
        },
    }
}

async fn fetch_project_versions(
    api: &ModrinthClient,
    remote_cache: &Option<Arc<RemoteCache>>,
    project_id: &str,
    vers_key: &str,
    vers_slot: CachedSlot<Vec<ProjectVersion>>,
    cancel: CancellationToken,
) -> silex_content::Result<(Vec<ProjectVersion>, bool)> {
    match vers_slot {
        CachedSlot::Fresh(cached) => Ok((cached, false)),
        CachedSlot::Stale(stale) => match api
            .list_project_versions_conditional(
                project_id,
                &ListVersionsQuery::default(),
                Some(&stale.validators),
                cancel,
            )
            .await?
        {
            ConditionalResponse::NotModified {
                etag,
                last_modified,
            } => {
                cache_touch_revalidated(
                    remote_cache,
                    vers_key,
                    etag.as_deref(),
                    last_modified.as_deref(),
                );
                Ok((stale.value, false))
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
                    remote_cache,
                    vers_key,
                    VERSIONS_CACHE_CATEGORY,
                    &value,
                    &validators,
                );
                Ok((value, true))
            }
        },
        CachedSlot::Miss => match api
            .list_project_versions_conditional(
                project_id,
                &ListVersionsQuery::default(),
                None,
                cancel,
            )
            .await?
        {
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
                    remote_cache,
                    vers_key,
                    VERSIONS_CACHE_CATEGORY,
                    &value,
                    &validators,
                );
                Ok((value, true))
            }
            ConditionalResponse::NotModified { .. } => {
                Err(silex_content::ContentError::ModrinthApi {
                    status: Some(304),
                    url: project_id.to_owned(),
                    detail: "unexpected 304 Not Modified without cached versions".to_owned(),
                })
            }
        },
    }
}

pub(super) async fn fetch_project_bundle(
    req: ProjectBundleRequest,
) -> silex_content::Result<ProjectBundleResult> {
    let ProjectBundleRequest {
        http_client,
        mirror,
        remote_cache,
        project_id,
        proj_key,
        vers_key,
        proj_slot,
        vers_slot,
        cancel,
    } = req;
    let api = ModrinthClient::new(http_client).with_mirror_provider(mirror);

    let (proj_res, vers_res) = tokio::join!(
        fetch_project_detail(
            &api,
            &remote_cache,
            &project_id,
            &proj_key,
            proj_slot,
            cancel.clone(),
        ),
        fetch_project_versions(
            &api,
            &remote_cache,
            &project_id,
            &vers_key,
            vers_slot,
            cancel,
        ),
    );
    let (detail, proj_changed) = proj_res?;
    let (versions, vers_changed) = vers_res?;

    Ok(ProjectBundleResult {
        detail,
        versions,
        any_changed: proj_changed || vers_changed,
    })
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
                            s.dependency_projects.insert(dep.id.clone(), dep);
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
        let dep_ids = collect_expanded_dependency_ids(
            &s.selected_versions,
            s.project_type,
            &s.expanded_version_groups,
        );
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
                s.dependency_projects.insert(proj.id.clone(), proj);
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

/// 打开指定项目的详情与全量版本列表（乐观首屏 + 并发拉取 + 按需前置依赖补齐 + SWR 缓存）。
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

    let proj_key = project_cache_key(&project_id);
    let vers_key = versions_cache_key(&project_id);

    let proj_lookup =
        cache_get_json_with_meta::<ProjectDetail>(&remote_cache, &proj_key, PROJECT_SOFT_TTL);
    let vers_lookup = cache_get_json_with_meta::<Vec<ProjectVersion>>(
        &remote_cache,
        &vers_key,
        VERSIONS_SOFT_TTL,
    );

    let proj_fresh = proj_lookup.is_fresh();
    let vers_fresh = vers_lookup.is_fresh();
    let cached_proj = proj_lookup.value().map(|c| c.value.clone());
    let cached_vers = vers_lookup.value().map(|c| c.value.clone());

    let (
        preferred_mc,
        preferred_loader,
        project_type,
        seq,
        icon_cancel,
        initial_urls,
        immediate,
        prefetch_registry,
    ) = match (cached_proj, cached_vers) {
        (Some(detail), Some(versions)) => {
            let bundle_fresh = proj_fresh && vers_fresh;
            let icon_urls: Vec<String> = detail.icon_url.clone().into_iter().collect();

            let (preferred_mc, preferred_loader, project_type, seq, icon_cancel, prefetch_registry) =
                modrinth.update(cx, |s, cx| {
                    // 仅取消尚未触发的悬停防抖定时器，保留可能可复用的在途悬停预取。
                    s.cancel_hover_prefetch_debounce();
                    let seq = s.cancel_detail();
                    let icon_cancel = s.reset_detail_icon_batch();
                    let preferred_mc = s.game_version.clone();
                    let preferred_loader = s.loader.clone();
                    let project_type = s.project_type;
                    let prefetch_registry = Arc::clone(&s.prefetch_registry);
                    s.reset_detail_fields();
                    s.detail_cancel = if bundle_fresh {
                        None
                    } else {
                        Some(cancel.clone())
                    };
                    s.detail_loading = false;
                    apply_project_detail_to_store(
                        s,
                        &instances,
                        project_type,
                        &preferred_mc,
                        &preferred_loader,
                        detail,
                        versions,
                        false,
                        cx,
                    );
                    cx.notify();
                    (
                        preferred_mc,
                        preferred_loader,
                        project_type,
                        seq,
                        icon_cancel,
                        prefetch_registry,
                    )
                });

            (
                preferred_mc,
                preferred_loader,
                project_type,
                seq,
                icon_cancel,
                icon_urls,
                Some(bundle_fresh),
                prefetch_registry,
            )
        }
        (cached_proj_opt, _) => {
            let (
                preferred_mc,
                preferred_loader,
                project_type,
                seq,
                icon_cancel,
                icon_urls,
                prefetch_registry,
            ) = modrinth.update(cx, |s, cx| {
                // 仅取消尚未触发的悬停防抖定时器，保留可能可复用的在途悬停预取。
                s.cancel_hover_prefetch_debounce();
                let optimistic = cached_proj_opt.or_else(|| find_optimistic_detail(s, &project_id));
                let seq = s.cancel_detail();
                let icon_cancel = s.reset_detail_icon_batch();
                let preferred_mc = s.game_version.clone();
                let preferred_loader = s.loader.clone();
                let project_type = s.project_type;
                let prefetch_registry = Arc::clone(&s.prefetch_registry);
                s.reset_detail_fields();
                s.detail_cancel = Some(cancel.clone());
                let icon_urls: Vec<String> = optimistic
                    .as_ref()
                    .and_then(|p| p.icon_url.clone())
                    .into_iter()
                    .collect();
                s.selected_project = optimistic;
                s.detail_loading = true;
                s.last_error = None;
                cx.notify();
                (
                    preferred_mc,
                    preferred_loader,
                    project_type,
                    seq,
                    icon_cancel,
                    icon_urls,
                    prefetch_registry,
                )
            });

            (
                preferred_mc,
                preferred_loader,
                project_type,
                seq,
                icon_cancel,
                icon_urls,
                None,
                prefetch_registry,
            )
        }
    };

    if !initial_urls.is_empty() {
        icons::prefetch_icons(initial_urls, icon_cancel.clone(), cx);
    }

    let silent_revalidate = match immediate {
        Some(true) => {
            ensure_expanded_dependencies_loaded(cx);
            return;
        }
        Some(false) => {
            ensure_expanded_dependencies_loaded(cx);
            true
        }
        None => false,
    };

    let in_flight_rx = prefetch_registry.subscribe(&project_id);
    let proj_slot = CachedSlot::from(proj_lookup);
    let vers_slot = CachedSlot::from(vers_lookup);
    let Some(task) = TokioRuntime::spawn(cx, async move {
        if let Some(rx) = in_flight_rx {
            match wait_for_prefetch(rx, &cancel).await {
                None => {
                    return Err(silex_content::ContentError::Core(
                        silex_core::CoreError::Cancelled,
                    ));
                }
                Some(PrefetchBundleOutcome::Ready {
                    detail,
                    versions,
                    any_changed,
                }) => {
                    return Ok(ProjectBundleResult {
                        detail: *detail,
                        versions,
                        any_changed,
                    });
                }
                Some(PrefetchBundleOutcome::Failed) => {
                    // 在途预取失败后重查缓存（保留已成功写入的半边结果）再回退常规拉取。
                    let refreshed_proj =
                        CachedSlot::from(cache_get_json_with_meta::<ProjectDetail>(
                            &remote_cache,
                            &proj_key,
                            PROJECT_SOFT_TTL,
                        ));
                    let refreshed_vers =
                        CachedSlot::from(cache_get_json_with_meta::<Vec<ProjectVersion>>(
                            &remote_cache,
                            &vers_key,
                            VERSIONS_SOFT_TTL,
                        ));
                    return fetch_project_bundle(ProjectBundleRequest {
                        http_client,
                        mirror,
                        remote_cache,
                        project_id,
                        proj_key,
                        vers_key,
                        proj_slot: refreshed_proj,
                        vers_slot: refreshed_vers,
                        cancel,
                    })
                    .await;
                }
            }
        }
        fetch_project_bundle(ProjectBundleRequest {
            http_client,
            mirror,
            remote_cache,
            project_id,
            proj_key,
            vers_key,
            proj_slot,
            vers_slot,
            cancel,
        })
        .await
    }) else {
        return;
    };

    cx.spawn(async move |cx: &mut AsyncApp| {
        let outcome = task.await;
        cx.update(|cx| {
            let (prefetch_urls, should_ensure_deps) = modrinth.update(cx, |s, cx| {
                if s.detail_seq != seq {
                    return (None, false);
                }
                if !silent_revalidate {
                    s.detail_loading = false;
                }
                let mut urls = None;
                let mut ensure_deps = false;
                let mut should_notify = !silent_revalidate;
                match outcome {
                    Ok(Ok(bundle)) => {
                        if !silent_revalidate || bundle.any_changed {
                            urls = Some(
                                bundle
                                    .detail
                                    .icon_url
                                    .clone()
                                    .into_iter()
                                    .collect::<Vec<_>>(),
                            );
                            apply_project_detail_to_store(
                                s,
                                &instances,
                                project_type,
                                &preferred_mc,
                                &preferred_loader,
                                bundle.detail,
                                bundle.versions,
                                silent_revalidate,
                                cx,
                            );
                            should_notify = true;
                            ensure_deps = true;
                        }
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
                if !ensure_deps && s.dep_in_flight.is_empty() {
                    s.detail_cancel = None;
                }
                if should_notify {
                    cx.notify();
                }
                (urls, ensure_deps)
            });
            if let Some(urls) = prefetch_urls
                && !urls.is_empty()
            {
                icons::prefetch_icons(urls, icon_cancel, cx);
            }
            if should_ensure_deps {
                ensure_expanded_dependencies_loaded(cx);
            }
        });
    })
    .detach();
}

#[cfg(test)]
mod tests {
    use silex_content::modrinth::{DependencyType, VersionDependency};

    use super::*;

    fn make_dep(project_id: Option<&str>, dependency_type: DependencyType) -> VersionDependency {
        VersionDependency {
            version_id: None,
            project_id: project_id.map(str::to_owned),
            file_name: None,
            dependency_type,
        }
    }

    fn make_version(
        id: &str,
        mc: &str,
        loader: &str,
        dependencies: Vec<VersionDependency>,
    ) -> ProjectVersion {
        ProjectVersion {
            id: id.to_owned(),
            game_versions: vec![mc.to_owned()],
            loaders: vec![loader.to_owned()],
            dependencies,
            ..ProjectVersion::default()
        }
    }

    #[test]
    fn collect_expanded_dependency_ids_only_scans_expanded_groups() {
        let versions = vec![
            make_version(
                "v1",
                "1.21.4",
                "fabric",
                vec![
                    make_dep(Some("dep-req-214"), DependencyType::Required),
                    make_dep(Some("dep-opt-214"), DependencyType::Optional),
                    make_dep(Some("dep-incompat-214"), DependencyType::Incompatible),
                    make_dep(Some("   "), DependencyType::Required),
                    make_dep(None, DependencyType::Required),
                ],
            ),
            make_version(
                "v2",
                "1.21.4",
                "fabric",
                vec![
                    make_dep(Some("dep-req-214"), DependencyType::Required),
                    make_dep(Some("dep-shared"), DependencyType::Optional),
                ],
            ),
            make_version(
                "v3",
                "1.18.2",
                "fabric",
                vec![
                    make_dep(Some("dep-legacy-1182"), DependencyType::Required),
                    make_dep(Some("dep-shared"), DependencyType::Required),
                    make_dep(Some("dep-legacy-opt"), DependencyType::Optional),
                ],
            ),
        ];

        // 1. expanded_groups 为空时返回空列表
        let empty = HashSet::new();
        assert!(collect_expanded_dependency_ids(&versions, ProjectType::Mod, &empty).is_empty());

        // 2. 仅展开 1.21.4::fabric 分组时，不包含折叠分组 1.18.2 的历史依赖
        let mut expanded = HashSet::from(["1.21.4::fabric".to_owned()]);
        let only_214 = collect_expanded_dependency_ids(&versions, ProjectType::Mod, &expanded);
        assert_eq!(
            only_214,
            vec![
                "dep-req-214".to_owned(),
                "dep-opt-214".to_owned(),
                "dep-shared".to_owned(),
            ]
        );
        assert!(!only_214.contains(&"dep-legacy-1182".to_owned()));
        assert!(!only_214.contains(&"dep-legacy-opt".to_owned()));
        assert!(!only_214.contains(&"dep-incompat-214".to_owned()));

        // 3. 额外展开 1.18.2::fabric 分组后，能增量收集到对应依赖且保持跨分组去重
        expanded.insert("1.18.2::fabric".to_owned());
        let both = collect_expanded_dependency_ids(&versions, ProjectType::Mod, &expanded);
        assert_eq!(
            both,
            vec![
                "dep-req-214".to_owned(),
                "dep-opt-214".to_owned(),
                "dep-shared".to_owned(),
                "dep-legacy-1182".to_owned(),
                "dep-legacy-opt".to_owned(),
            ]
        );
    }

    #[test]
    fn find_optimistic_detail_prefers_search_hit_and_falls_back_to_dependency_projects() {
        let mut store = CommunityStoreState::with_limit(20);
        store.hits.push(SearchHit {
            project_id: "AANobbMI".to_owned(),
            slug: "sodium".to_owned(),
            project_type: Some(ProjectType::Mod),
            title: "Sodium".to_owned(),
            description: "Modern rendering engine".to_owned(),
            display_categories: vec!["optimization".to_owned()],
            categories: vec!["fabric".to_owned(), "optimization".to_owned()],
            versions: vec!["1.21.1".to_owned()],
            downloads: 50_000_000,
            follows: 250_000,
            icon_url: Some("https://cdn.modrinth.com/sodium.png".to_owned()),
            client_side: Some("required".to_owned()),
            server_side: Some("unsupported".to_owned()),
            ..SearchHit::default()
        });
        store.dependency_projects.insert(
            "P7dR8mSH".to_owned(),
            ProjectDetail {
                id: "P7dR8mSH".to_owned(),
                slug: "fabric-api".to_owned(),
                project_type: Some(ProjectType::Mod),
                title: "Fabric API".to_owned(),
                description: "Core hooks".to_owned(),
                downloads: 90_000_000,
                ..ProjectDetail::default()
            },
        );

        let by_id = find_optimistic_detail(&store, "AANobbMI");
        assert!(by_id.is_some());
        if let Some(detail) = by_id {
            assert_eq!(detail.id, "AANobbMI");
            assert_eq!(detail.slug, "sodium");
            assert_eq!(detail.title, "Sodium");
            assert_eq!(detail.categories, vec!["optimization".to_owned()]);
            assert_eq!(detail.downloads, 50_000_000);
            assert_eq!(detail.followers, 250_000);
            assert_eq!(
                detail.icon_url.as_deref(),
                Some("https://cdn.modrinth.com/sodium.png")
            );
        }

        let by_slug = find_optimistic_detail(&store, "sodium");
        assert_eq!(by_slug.map(|d| d.id), Some("AANobbMI".to_owned()));

        let from_dep = find_optimistic_detail(&store, "P7dR8mSH");
        assert_eq!(from_dep.map(|d| d.title), Some("Fabric API".to_owned()));

        let from_dep_slug = find_optimistic_detail(&store, "fabric-api");
        assert_eq!(from_dep_slug.map(|d| d.id), Some("P7dR8mSH".to_owned()));

        assert!(find_optimistic_detail(&store, "non-existent").is_none());
    }
}

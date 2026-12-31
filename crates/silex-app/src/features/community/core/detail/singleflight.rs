//! Modrinth 项目详情单飞拉取执行器、异步落盘与后台刷新派发。

use std::borrow::Cow;
use std::sync::Arc;

use gpui_kit::{App, AsyncApp, Entity};
use silex_content::cache::RemoteCache;
use silex_content::modrinth::{CacheValidators, ProjectDetail, ProjectType, ProjectVersion};
use silex_core::net::MirrorProvider;
use tokio_util::sync::CancellationToken;

use crate::features::community::CommunityStoreState;
use crate::features::community::core::detail::apply::{
    ApplyProjectDetailParams, apply_project_detail_to_store,
};
use crate::features::community::core::detail::deps::ensure_expanded_dependencies_loaded;
use crate::features::community::core::detail::fetch::{
    CachedSlot, ProjectBundleRequest, ProjectBundleResult, fetch_project_bundle,
};
use crate::features::community::core::icons;
use crate::features::community::core::prefetch::{
    PrefetchBundleOutcome, PrefetchRegistry, SingleflightSlot, wait_for_prefetch,
};
use crate::features::community::core::store::cache::{
    PROJECT_SOFT_TTL, VERSIONS_SOFT_TTL, cache_get_json_with_meta, cache_put_project_bundle,
    project_cache_key, versions_cache_key,
};
use crate::features::community::core::store::l1_cache::CommunityL1Cache;
use crate::features::instances::core::InstanceStoreState;
use crate::infra::runtime::TokioRuntime;

/// 后台网络刷新详情页所需的上下文快照。
pub(super) struct DetailRefreshContext {
    pub(super) http_client: reqwest::Client,
    pub(super) mirror: Arc<dyn MirrorProvider>,
    pub(super) remote_cache: Option<Arc<RemoteCache>>,
    pub(super) modrinth: Entity<CommunityStoreState>,
    pub(super) instances: Entity<InstanceStoreState>,
    pub(super) l1_cache: Arc<CommunityL1Cache>,
    pub(super) prefetch_registry: Arc<PrefetchRegistry>,
    pub(super) project_id: String,
    pub(super) project_type: ProjectType,
    pub(super) preferred_mc: Option<String>,
    pub(super) preferred_loader: Option<String>,
    pub(super) seq: u64,
    pub(super) cancel: CancellationToken,
    pub(super) icon_cancel: CancellationToken,
}

struct SingleflightBundleParams {
    http_client: reqwest::Client,
    mirror: Arc<dyn MirrorProvider>,
    remote_cache: Option<Arc<RemoteCache>>,
    l1_cache: Arc<CommunityL1Cache>,
    registry: Arc<PrefetchRegistry>,
    project_id: String,
    proj_slot: CachedSlot<ProjectDetail>,
    vers_slot: CachedSlot<[ProjectVersion]>,
    cancel: CancellationToken,
}

/// 异步持久化项目详情与版本列表的参数包。
pub(super) struct PersistBundleParams {
    pub(super) remote_cache: Option<Arc<RemoteCache>>,
    pub(super) project_id: String,
    pub(super) detail: Arc<ProjectDetail>,
    pub(super) proj_validators: CacheValidators,
    pub(super) versions: Arc<[ProjectVersion]>,
    pub(super) vers_validators: CacheValidators,
}

/// 异步将悬停热槽消费后的项目详情与版本列表单事务落盘到 `RemoteCache`。
pub(super) fn spawn_persist_bundle_async(cx: &mut App, params: PersistBundleParams) {
    let PersistBundleParams {
        remote_cache,
        project_id,
        detail,
        proj_validators,
        versions,
        vers_validators,
    } = params;
    if remote_cache.is_none() {
        return;
    }
    if let Some(task) = TokioRuntime::spawn(cx, async move {
        drop(
            tokio::task::spawn_blocking(move || {
                cache_put_project_bundle(
                    &remote_cache,
                    &project_id,
                    &detail,
                    &proj_validators,
                    &versions,
                    &vers_validators,
                );
            })
            .await,
        );
    }) {
        task.detach();
    }
}

struct SingleflightBundleOutcome {
    detail: Arc<ProjectDetail>,
    versions: Arc<[ProjectVersion]>,
    any_changed: bool,
}

/// 通过单飞注册表拉取或复用在途的项目详情与版本列表，并回填 L1 缓存与 SQLite。
async fn execute_singleflight_bundle(
    params: SingleflightBundleParams,
) -> silex_content::Result<SingleflightBundleOutcome> {
    let SingleflightBundleParams {
        http_client,
        mirror,
        remote_cache,
        l1_cache,
        registry,
        project_id,
        proj_slot,
        vers_slot,
        cancel,
    } = params;
    let proj_key = project_cache_key(&project_id);
    let vers_key = versions_cache_key(&project_id);

    match registry.acquire_or_subscribe(&project_id) {
        Some(SingleflightSlot::Subscriber(rx)) => match wait_for_prefetch(rx, &cancel).await {
            None => Err(silex_content::ContentError::Core(
                silex_core::CoreError::Cancelled,
            )),
            Some(PrefetchBundleOutcome::Ready {
                detail,
                versions,
                any_changed,
            }) => {
                let hot = registry.take_hover_hot_slot(&project_id);
                let had_hot = hot.is_some();
                let (proj_validators, vers_validators) = hot
                    .map(|b| (b.proj_validators, b.vers_validators))
                    .unwrap_or_default();
                if had_hot && remote_cache.is_some() {
                    l1_cache.put_project(
                        project_id.clone(),
                        Arc::clone(&detail),
                        proj_validators.clone(),
                    );
                    l1_cache.put_versions(
                        project_id.clone(),
                        Arc::clone(&versions),
                        vers_validators.clone(),
                    );
                    let d_bg = Arc::clone(&detail);
                    let v_bg = Arc::clone(&versions);
                    drop(
                        tokio::task::spawn_blocking(move || {
                            cache_put_project_bundle(
                                &remote_cache,
                                &project_id,
                                &d_bg,
                                &proj_validators,
                                &v_bg,
                                &vers_validators,
                            );
                        })
                        .await,
                    );
                } else {
                    l1_cache.put_project(project_id.clone(), Arc::clone(&detail), proj_validators);
                    l1_cache.put_versions(project_id, Arc::clone(&versions), vers_validators);
                }
                Ok(SingleflightBundleOutcome {
                    detail,
                    versions,
                    any_changed,
                })
            }
            Some(PrefetchBundleOutcome::Failed) => {
                let (remote_cache, proj_key, vers_key, refreshed_proj, refreshed_vers) =
                    tokio::task::spawn_blocking(move || {
                        let p = CachedSlot::from(cache_get_json_with_meta::<ProjectDetail>(
                            &remote_cache,
                            &proj_key,
                            PROJECT_SOFT_TTL,
                        ));
                        let v = CachedSlot::from(cache_get_json_with_meta::<Vec<ProjectVersion>>(
                            &remote_cache,
                            &vers_key,
                            VERSIONS_SOFT_TTL,
                        ));
                        (remote_cache, proj_key, vers_key, p, v)
                    })
                    .await
                    .unwrap_or_else(|_| {
                        (
                            None,
                            String::new(),
                            String::new(),
                            CachedSlot::Miss,
                            CachedSlot::Miss,
                        )
                    });

                let bundle = fetch_project_bundle(ProjectBundleRequest {
                    http_client,
                    mirror,
                    remote_cache,
                    project_id: project_id.clone(),
                    proj_key,
                    vers_key,
                    proj_slot: refreshed_proj,
                    vers_slot: refreshed_vers,
                    persist_to_disk: true,
                    cancel,
                })
                .await?;
                Ok(store_bundle_in_l1(&l1_cache, project_id, bundle))
            }
        },
        Some(SingleflightSlot::Leader(guard)) => {
            let fetch_cancel = cancel.child_token();
            let result = fetch_project_bundle(ProjectBundleRequest {
                http_client,
                mirror,
                remote_cache,
                project_id: project_id.clone(),
                proj_key,
                vers_key,
                proj_slot,
                vers_slot,
                persist_to_disk: true,
                cancel: fetch_cancel,
            })
            .await;

            match result {
                Ok(bundle) => {
                    let outcome = store_bundle_in_l1(&l1_cache, project_id, bundle);
                    guard.complete(PrefetchBundleOutcome::Ready {
                        detail: Arc::clone(&outcome.detail),
                        versions: Arc::clone(&outcome.versions),
                        any_changed: outcome.any_changed,
                    });
                    Ok(outcome)
                }
                Err(err) => {
                    guard.complete(PrefetchBundleOutcome::Failed);
                    Err(err)
                }
            }
        }
        None => {
            let bundle = fetch_project_bundle(ProjectBundleRequest {
                http_client,
                mirror,
                remote_cache,
                project_id: project_id.clone(),
                proj_key,
                vers_key,
                proj_slot,
                vers_slot,
                persist_to_disk: true,
                cancel,
            })
            .await?;
            Ok(store_bundle_in_l1(&l1_cache, project_id, bundle))
        }
    }
}

fn store_bundle_in_l1(
    l1_cache: &CommunityL1Cache,
    project_id: String,
    bundle: ProjectBundleResult,
) -> SingleflightBundleOutcome {
    l1_cache.put_project(
        project_id.clone(),
        Arc::clone(&bundle.detail),
        bundle.proj_validators,
    );
    l1_cache.put_versions(
        project_id,
        Arc::clone(&bundle.versions),
        bundle.vers_validators,
    );
    SingleflightBundleOutcome {
        detail: bundle.detail,
        versions: bundle.versions,
        any_changed: bundle.any_changed,
    }
}

/// 派发后台单飞网络刷新任务并将结果回填至社区状态实体。
pub(super) fn spawn_network_detail_refresh(
    cx: &mut App,
    ctx: DetailRefreshContext,
    proj_slot: CachedSlot<ProjectDetail>,
    vers_slot: CachedSlot<[ProjectVersion]>,
    silent_revalidate: bool,
) {
    let DetailRefreshContext {
        http_client,
        mirror,
        remote_cache,
        modrinth,
        instances,
        l1_cache,
        prefetch_registry,
        project_id,
        project_type,
        preferred_mc,
        preferred_loader,
        seq,
        cancel,
        icon_cancel,
    } = ctx;

    let Some(task) = TokioRuntime::spawn(cx, async move {
        execute_singleflight_bundle(SingleflightBundleParams {
            http_client,
            mirror,
            remote_cache,
            l1_cache,
            registry: prefetch_registry,
            project_id,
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
                if s.detail.seq != seq {
                    return (None, false);
                }
                if !silent_revalidate {
                    s.detail.loading = false;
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
                                ApplyProjectDetailParams {
                                    instances: &instances,
                                    project_type,
                                    preferred_mc: preferred_mc.map(Cow::Owned),
                                    preferred_loader: preferred_loader.map(Cow::Owned),
                                    detail: bundle.detail,
                                    versions: bundle.versions,
                                    preserve_expanded: silent_revalidate,
                                },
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
                if !ensure_deps && s.detail.dep_in_flight.is_empty() {
                    s.detail.cancel = None;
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

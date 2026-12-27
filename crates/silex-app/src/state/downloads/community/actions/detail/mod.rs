//! Modrinth 项目详情、版本列表与前置依赖元数据异步拉取动作入口。

mod apply;
mod deps;
mod fetch;
#[cfg(test)]
#[path = "../../../../../../tests/unit/community/detail.rs"]
mod tests;

use std::sync::Arc;

use gpui_kit::{App, AsyncApp};
use silex_content::cache::CacheLookup;
use silex_content::modrinth::{ProjectDetail, ProjectVersion};
use tokio_util::sync::CancellationToken;

use crate::runtime::TokioRuntime;
use crate::state::AppState;
use crate::state::downloads::community::actions::cache::{
    PROJECT_SOFT_TTL, VERSIONS_SOFT_TTL, cache_get_json_with_meta, project_cache_key,
    versions_cache_key,
};
use crate::state::downloads::community::actions::prefetch::{
    PrefetchBundleOutcome, wait_for_prefetch,
};
use crate::state::downloads::community::icons;

use apply::{apply_project_detail_to_store, find_optimistic_detail};
pub(crate) use deps::ensure_expanded_dependencies_loaded;
pub(super) use fetch::{
    CachedSlot, ProjectBundleRequest, ProjectBundleResult, fetch_project_bundle,
};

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

    let proj_key = project_cache_key(&project_id);
    let vers_key = versions_cache_key(&project_id);

    let proj_lookup =
        cache_get_json_with_meta::<ProjectDetail>(&remote_cache, &proj_key, PROJECT_SOFT_TTL);
    let vers_lookup = cache_get_json_with_meta::<Vec<ProjectVersion>>(
        &remote_cache,
        &vers_key,
        VERSIONS_SOFT_TTL,
    );

    // 热门路径：项目详情与版本列表均命中 Fresh 缓存，直接消费所有权，零克隆返回。
    if proj_lookup.is_fresh() && vers_lookup.is_fresh() {
        if let (CacheLookup::Fresh(proj), CacheLookup::Fresh(vers)) = (proj_lookup, vers_lookup) {
            let icon_urls: Vec<String> = proj.value.icon_url.clone().into_iter().collect();
            let icon_cancel = modrinth.update(cx, |s, cx| {
                s.cancel_hover_prefetch_debounce();
                s.cancel_detail();
                let icon_cancel = s.reset_detail_icon_batch();
                let preferred_mc = s.game_version.clone();
                let preferred_loader = s.loader.clone();
                let project_type = s.project_type;
                s.reset_detail_fields();
                s.detail_cancel = None;
                s.detail_loading = false;
                apply_project_detail_to_store(
                    s,
                    &instances,
                    project_type,
                    &preferred_mc,
                    &preferred_loader,
                    proj.value,
                    vers.value,
                    false,
                    cx,
                );
                cx.notify();
                icon_cancel
            });
            if !icon_urls.is_empty() {
                icons::prefetch_icons(icon_urls, icon_cancel, cx);
            }
            ensure_expanded_dependencies_loaded(cx);
        }
        return;
    }

    let cancel = CancellationToken::new();
    let cached_proj = proj_lookup.value().map(|c| c.value.clone());
    let cached_vers = vers_lookup.value().map(|c| c.value.clone());

    let (
        preferred_mc,
        preferred_loader,
        project_type,
        seq,
        icon_cancel,
        initial_urls,
        silent_revalidate,
        prefetch_registry,
    ) = match (cached_proj, cached_vers) {
        (Some(detail), Some(versions)) => {
            let icon_urls: Vec<String> = detail.icon_url.clone().into_iter().collect();
            let (preferred_mc, preferred_loader, project_type, seq, icon_cancel, prefetch_registry) =
                modrinth.update(cx, |s, cx| {
                    s.cancel_hover_prefetch_debounce();
                    let seq = s.cancel_detail();
                    let icon_cancel = s.reset_detail_icon_batch();
                    let preferred_mc = s.game_version.clone();
                    let preferred_loader = s.loader.clone();
                    let project_type = s.project_type;
                    let prefetch_registry = Arc::clone(&s.prefetch_registry);
                    s.reset_detail_fields();
                    s.detail_cancel = Some(cancel.clone());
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
                true,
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
                s.cancel_hover_prefetch_debounce();
                let optimistic = cached_proj_opt
                    .map(Arc::new)
                    .or_else(|| find_optimistic_detail(s, &project_id));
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
                false,
                prefetch_registry,
            )
        }
    };

    if !initial_urls.is_empty() {
        icons::prefetch_icons(initial_urls, icon_cancel.clone(), cx);
    }
    if silent_revalidate {
        ensure_expanded_dependencies_loaded(cx);
    }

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

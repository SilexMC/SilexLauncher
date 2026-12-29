//! 项目详情打开路径 C：乐观首屏展示、后台 L2 SQLite 读取与单飞网络刷新衔接。

use std::sync::Arc;

use gpui_kit::{App, AsyncApp};
use silex_content::cache::CacheLookup;
use silex_content::modrinth::{ProjectDetail, ProjectVersion};
use tokio_util::sync::CancellationToken;

use crate::features::community::core::detail::apply::{
    ApplyProjectDetailParams, apply_project_detail_to_store, find_optimistic_detail,
};
use crate::features::community::core::detail::deps::ensure_expanded_dependencies_loaded;
use crate::features::community::core::detail::fetch::CachedSlot;
use crate::features::community::core::detail::singleflight::spawn_network_detail_refresh;
use crate::features::community::core::detail::{DetailOpenServices, DetailSessionMeta};
use crate::features::community::core::icons;
use crate::features::community::core::store::cache::{
    PROJECT_SOFT_TTL, VERSIONS_SOFT_TTL, cache_get_json_with_meta, project_cache_key,
    versions_cache_key,
};
use crate::features::community::core::store::l1_cache::L1Entry;
use crate::infra::runtime::TokioRuntime;

fn apply_l2_detail_hit(
    cx: &mut App,
    services: &DetailOpenServices,
    meta: &DetailSessionMeta,
    detail: ProjectDetail,
    versions: Vec<ProjectVersion>,
    clear_cancel: bool,
) {
    let urls: Vec<String> = detail.icon_url.clone().into_iter().collect();
    services.modrinth.update(cx, |s, cx| {
        if s.detail.seq != meta.seq {
            return;
        }
        s.detail.loading = false;
        if clear_cancel {
            s.detail.cancel = None;
        }
        apply_project_detail_to_store(
            s,
            ApplyProjectDetailParams {
                instances: &services.instances,
                project_type: meta.project_type,
                preferred_mc: &meta.preferred_mc,
                preferred_loader: &meta.preferred_loader,
                detail,
                versions,
                preserve_expanded: false,
            },
            cx,
        );
        cx.notify();
    });
    if !urls.is_empty() {
        icons::prefetch_icons(urls, meta.icon_cancel.clone(), cx);
    }
    ensure_expanded_dependencies_loaded(cx);
}

/// 路径 C：L1 未命中，主线程先展示乐观摘要，将 L2 SQLite 读取与单飞网络刷新移至后台。
pub(super) fn open_from_l2_and_network(
    cx: &mut App,
    services: DetailOpenServices,
    project_id: String,
    l1_proj_val: Option<L1Entry<ProjectDetail>>,
) {
    let cancel = CancellationToken::new();
    let (preferred_mc, preferred_loader, project_type, seq, icon_cancel, optimistic_urls) =
        services.modrinth.update(cx, |s, cx| {
            s.cancel_hover_prefetch_debounce();
            let optimistic = l1_proj_val
                .map(|e| e.value)
                .or_else(|| find_optimistic_detail(s, &project_id));
            let seq = s.cancel_detail();
            let icon_cancel = s.reset_detail_icon_batch();
            let preferred_mc = s.search.game_version.clone();
            let preferred_loader = s.search.loader.clone();
            let project_type = s.search.project_type;
            s.reset_detail_fields();
            s.detail.cancel = Some(cancel.clone());
            let urls: Vec<String> = optimistic
                .as_ref()
                .and_then(|p| p.icon_url.clone())
                .into_iter()
                .collect();
            s.detail.selected_project = optimistic;
            s.detail.loading = true;
            s.last_error = None;
            cx.notify();
            (
                preferred_mc,
                preferred_loader,
                project_type,
                seq,
                icon_cancel,
                urls,
            )
        });
    if !optimistic_urls.is_empty() {
        icons::prefetch_icons(optimistic_urls, icon_cancel.clone(), cx);
    }

    let proj_key = project_cache_key(&project_id);
    let vers_key = versions_cache_key(&project_id);
    let cache_for_l2 = services.remote_cache.clone();
    let Some(l2_task) = TokioRuntime::spawn(cx, async move {
        tokio::task::spawn_blocking(move || {
            let p = cache_get_json_with_meta::<ProjectDetail>(
                &cache_for_l2,
                &proj_key,
                PROJECT_SOFT_TTL,
            );
            let v = cache_get_json_with_meta::<Vec<ProjectVersion>>(
                &cache_for_l2,
                &vers_key,
                VERSIONS_SOFT_TTL,
            );
            (p, v)
        })
        .await
    }) else {
        return;
    };

    let meta = DetailSessionMeta {
        project_id,
        project_type,
        preferred_mc,
        preferred_loader,
        seq,
        cancel,
        icon_cancel,
    };

    cx.spawn(async move |cx: &mut AsyncApp| {
        let Ok(Ok((proj_lookup, vers_lookup))) = l2_task.await else {
            return;
        };
        cx.update(|cx| {
            if services.modrinth.read(cx).detail.seq != meta.seq {
                return;
            }
            if let Some(p) = proj_lookup.value() {
                services.l1_cache.put_project(
                    meta.project_id.clone(),
                    Arc::new(p.value.clone()),
                    p.validators.clone(),
                );
            }
            if let Some(v) = vers_lookup.value() {
                services.l1_cache.put_versions(
                    meta.project_id.clone(),
                    Arc::new(v.value.clone()),
                    v.validators.clone(),
                );
            }

            if proj_lookup.is_fresh() && vers_lookup.is_fresh() {
                if let (CacheLookup::Fresh(p), CacheLookup::Fresh(v)) = (proj_lookup, vers_lookup) {
                    apply_l2_detail_hit(cx, &services, &meta, p.value, v.value, true);
                }
                return;
            }

            let silent_revalidate = match (proj_lookup.value(), vers_lookup.value()) {
                (Some(p), Some(v)) => {
                    apply_l2_detail_hit(
                        cx,
                        &services,
                        &meta,
                        p.value.clone(),
                        v.value.clone(),
                        false,
                    );
                    true
                }
                _ => false,
            };

            spawn_network_detail_refresh(
                cx,
                services.into_refresh_context(meta),
                CachedSlot::from(proj_lookup),
                CachedSlot::from(vers_lookup),
                silent_revalidate,
            );
        });
    })
    .detach();
}

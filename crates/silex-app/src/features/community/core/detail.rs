//! Modrinth 项目详情、版本列表与前置依赖元数据异步拉取动作入口。

mod apply;
mod deps;
mod fetch;
mod singleflight;
#[cfg(test)]
#[path = "../../../../tests/unit/community/detail.rs"]
mod tests;

use std::sync::Arc;

use gpui_kit::{App, AsyncApp};
use silex_content::cache::CacheLookup;
use silex_content::modrinth::{ProjectDetail, ProjectVersion};
use tokio_util::sync::CancellationToken;

use crate::features::community::core::icons;
use crate::features::community::core::store::cache::{
    CachedJson, PROJECT_SOFT_TTL, VERSIONS_SOFT_TTL, cache_get_json_with_meta, project_cache_key,
    versions_cache_key,
};
use crate::features::community::core::store::l1_cache::L1Entry;
use crate::infra::runtime::TokioRuntime;
use crate::state::AppState;

use apply::{apply_project_detail_to_store, find_optimistic_detail};
pub(crate) use deps::ensure_expanded_dependencies_loaded;
pub(super) use fetch::{CachedSlot, ProjectBundleRequest, fetch_project_bundle};
use singleflight::{
    DetailRefreshContext, spawn_network_detail_refresh, spawn_persist_bundle_async,
};

fn l1_lookup_to_slot<T: Clone>(lookup: CacheLookup<L1Entry<T>>) -> CachedSlot<T> {
    match lookup {
        CacheLookup::Fresh(e) => CachedSlot::Fresh(CachedJson {
            value: (*e.value).clone(),
            validators: e.validators,
        }),
        CacheLookup::Stale(e) => CachedSlot::Stale(CachedJson {
            value: (*e.value).clone(),
            validators: e.validators,
        }),
        CacheLookup::Miss => CachedSlot::Miss,
    }
}

/// 打开指定项目的详情与全量版本列表（悬停热槽消费落盘 + L1 内存热缓存 + 后台 L2 读取 + 单飞去重）。
pub(crate) fn open_project_detail(cx: &mut App, project_id: String) {
    let (http_client, mirror, remote_cache, modrinth, instances) = {
        let app = cx.global::<AppState>();
        (
            app.http_client(),
            app.mirror_provider(),
            app.remote_cache(),
            crate::features::community::CommunityStoreGlobal::entity(cx),
            crate::features::instances::InstanceStoreGlobal::entity(cx),
        )
    };

    let (prefetch_registry, l1_cache) = {
        let s = modrinth.read(cx);
        (Arc::clone(&s.prefetch_registry), Arc::clone(&s.l1_cache))
    };

    // 路径 A：命中悬停短期内存热槽，立即展示、写 L1 并异步单事务落盘到 SQLite
    if let Some(hot) = prefetch_registry.take_hover_hot_slot(&project_id) {
        l1_cache.put_project(
            project_id.clone(),
            Arc::clone(&hot.detail),
            hot.proj_validators.clone(),
        );
        l1_cache.put_versions(
            project_id.clone(),
            Arc::clone(&hot.versions),
            hot.vers_validators.clone(),
        );
        let icon_urls: Vec<String> = hot.detail.icon_url.clone().into_iter().collect();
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
                (*hot.detail).clone(),
                (*hot.versions).clone(),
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
        spawn_persist_bundle_async(
            cx,
            remote_cache,
            project_id,
            hot.detail,
            hot.proj_validators,
            hot.versions,
            hot.vers_validators,
        );
        return;
    }

    // 路径 B：检查社区 L1 内存热缓存（主线程纯内存访问，零 SQLite、零解压、零反序列化）
    let l1_proj = l1_cache.get_project(&project_id, PROJECT_SOFT_TTL);
    let l1_vers = l1_cache.get_versions(&project_id, VERSIONS_SOFT_TTL);
    if l1_proj.is_fresh() && l1_vers.is_fresh() {
        if let (CacheLookup::Fresh(p), CacheLookup::Fresh(v)) = (l1_proj, l1_vers) {
            let icon_urls: Vec<String> = p.value.icon_url.clone().into_iter().collect();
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
                    (*p.value).clone(),
                    (*v.value).clone(),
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
    let l1_proj_val = l1_proj.value().cloned();
    let l1_vers_val = l1_vers.value().cloned();

    // 若 L1 两者皆命中（至少其一已过软 TTL），先立即展示旧数据再后台静默刷新
    if let (Some(p), Some(v)) = (l1_proj_val.clone(), l1_vers_val) {
        let icon_urls: Vec<String> = p.value.icon_url.clone().into_iter().collect();
        let (preferred_mc, preferred_loader, project_type, seq, icon_cancel) =
            modrinth.update(cx, |s, cx| {
                s.cancel_hover_prefetch_debounce();
                let seq = s.cancel_detail();
                let icon_cancel = s.reset_detail_icon_batch();
                let preferred_mc = s.game_version.clone();
                let preferred_loader = s.loader.clone();
                let project_type = s.project_type;
                s.reset_detail_fields();
                s.detail_cancel = Some(cancel.clone());
                s.detail_loading = false;
                apply_project_detail_to_store(
                    s,
                    &instances,
                    project_type,
                    &preferred_mc,
                    &preferred_loader,
                    (*p.value).clone(),
                    (*v.value).clone(),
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
                )
            });
        if !icon_urls.is_empty() {
            icons::prefetch_icons(icon_urls, icon_cancel.clone(), cx);
        }
        ensure_expanded_dependencies_loaded(cx);

        spawn_network_detail_refresh(
            cx,
            DetailRefreshContext {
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
            },
            l1_lookup_to_slot(l1_proj),
            l1_lookup_to_slot(l1_vers),
            true,
        );
        return;
    }

    // 路径 C：L1 未命中，主线程先展示内存乐观摘要，将 SQLite 读取 + 解压 + JSON 反序列化完全移出主线程
    let (preferred_mc, preferred_loader, project_type, seq, icon_cancel, optimistic_urls) =
        modrinth.update(cx, |s, cx| {
            s.cancel_hover_prefetch_debounce();
            let optimistic = l1_proj_val
                .map(|e| e.value)
                .or_else(|| find_optimistic_detail(s, &project_id));
            let seq = s.cancel_detail();
            let icon_cancel = s.reset_detail_icon_batch();
            let preferred_mc = s.game_version.clone();
            let preferred_loader = s.loader.clone();
            let project_type = s.project_type;
            s.reset_detail_fields();
            s.detail_cancel = Some(cancel.clone());
            let urls: Vec<String> = optimistic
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
                urls,
            )
        });
    if !optimistic_urls.is_empty() {
        icons::prefetch_icons(optimistic_urls, icon_cancel.clone(), cx);
    }

    let proj_key = project_cache_key(&project_id);
    let vers_key = versions_cache_key(&project_id);
    let cache_for_l2 = remote_cache.clone();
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

    cx.spawn(async move |cx: &mut AsyncApp| {
        let Ok(Ok((proj_lookup, vers_lookup))) = l2_task.await else {
            return;
        };
        cx.update(|cx| {
            if modrinth.read(cx).detail_seq != seq {
                return;
            }
            if let Some(p) = proj_lookup.value() {
                l1_cache.put_project(
                    project_id.clone(),
                    Arc::new(p.value.clone()),
                    p.validators.clone(),
                );
            }
            if let Some(v) = vers_lookup.value() {
                l1_cache.put_versions(
                    project_id.clone(),
                    Arc::new(v.value.clone()),
                    v.validators.clone(),
                );
            }

            if proj_lookup.is_fresh() && vers_lookup.is_fresh() {
                if let (CacheLookup::Fresh(p), CacheLookup::Fresh(v)) = (proj_lookup, vers_lookup) {
                    let urls: Vec<String> = p.value.icon_url.clone().into_iter().collect();
                    modrinth.update(cx, |s, cx| {
                        if s.detail_seq != seq {
                            return;
                        }
                        s.detail_loading = false;
                        s.detail_cancel = None;
                        apply_project_detail_to_store(
                            s,
                            &instances,
                            project_type,
                            &preferred_mc,
                            &preferred_loader,
                            p.value,
                            v.value,
                            false,
                            cx,
                        );
                        cx.notify();
                    });
                    if !urls.is_empty() {
                        icons::prefetch_icons(urls, icon_cancel, cx);
                    }
                    ensure_expanded_dependencies_loaded(cx);
                }
                return;
            }

            let silent_revalidate = match (proj_lookup.value(), vers_lookup.value()) {
                (Some(p), Some(v)) => {
                    let urls: Vec<String> = p.value.icon_url.clone().into_iter().collect();
                    modrinth.update(cx, |s, cx| {
                        if s.detail_seq != seq {
                            return;
                        }
                        s.detail_loading = false;
                        apply_project_detail_to_store(
                            s,
                            &instances,
                            project_type,
                            &preferred_mc,
                            &preferred_loader,
                            p.value.clone(),
                            v.value.clone(),
                            false,
                            cx,
                        );
                        cx.notify();
                    });
                    if !urls.is_empty() {
                        icons::prefetch_icons(urls, icon_cancel.clone(), cx);
                    }
                    ensure_expanded_dependencies_loaded(cx);
                    true
                }
                _ => false,
            };

            spawn_network_detail_refresh(
                cx,
                DetailRefreshContext {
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
                },
                CachedSlot::from(proj_lookup),
                CachedSlot::from(vers_lookup),
                silent_revalidate,
            );
        });
    })
    .detach();
}

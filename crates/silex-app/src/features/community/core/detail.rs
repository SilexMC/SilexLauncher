//! Modrinth 项目详情、版本列表与前置依赖元数据异步拉取动作入口。

pub(crate) mod apply;
pub(crate) mod deps;
pub(crate) mod fetch;
mod l2_open;
mod singleflight;

use std::sync::Arc;

use gpui_kit::{App, Entity};
use silex_content::cache::{CacheLookup, RemoteCache};
use silex_content::modrinth::{ProjectDetail, ProjectType, ProjectVersion};
use silex_core::net::MirrorProvider;
use tokio_util::sync::CancellationToken;

use crate::app::AppState;
use crate::features::community::CommunityStoreState;
use crate::features::community::core::icons;
use crate::features::community::core::prefetch::PrefetchRegistry;
use crate::features::community::core::store::cache::{
    CachedJson, PROJECT_SOFT_TTL, VERSIONS_SOFT_TTL,
};
use crate::features::community::core::store::l1_cache::{CommunityL1Cache, L1Entry};
use crate::features::instances::core::InstanceStoreState;

use apply::{ApplyProjectDetailParams, apply_project_detail_to_store};
pub(crate) use deps::ensure_expanded_dependencies_loaded;
pub(crate) use fetch::{CachedSlot, ProjectBundleRequest, fetch_project_bundle};
use l2_open::open_from_l2_and_network;
use singleflight::{
    DetailRefreshContext, spawn_network_detail_refresh, spawn_persist_bundle_async,
};

pub(super) struct DetailOpenServices {
    pub(super) http_client: reqwest::Client,
    pub(super) mirror: Arc<dyn MirrorProvider>,
    pub(super) remote_cache: Option<Arc<RemoteCache>>,
    pub(super) modrinth: Entity<CommunityStoreState>,
    pub(super) instances: Entity<InstanceStoreState>,
    pub(super) prefetch_registry: Arc<PrefetchRegistry>,
    pub(super) l1_cache: Arc<CommunityL1Cache>,
}

pub(super) struct DetailSessionMeta {
    pub(super) project_id: String,
    pub(super) project_type: ProjectType,
    pub(super) preferred_mc: Option<String>,
    pub(super) preferred_loader: Option<String>,
    pub(super) seq: u64,
    pub(super) cancel: CancellationToken,
    pub(super) icon_cancel: CancellationToken,
}

impl DetailOpenServices {
    fn into_refresh_context(self, meta: DetailSessionMeta) -> DetailRefreshContext {
        DetailRefreshContext {
            http_client: self.http_client,
            mirror: self.mirror,
            remote_cache: self.remote_cache,
            modrinth: self.modrinth,
            instances: self.instances,
            l1_cache: self.l1_cache,
            prefetch_registry: self.prefetch_registry,
            project_id: meta.project_id,
            project_type: meta.project_type,
            preferred_mc: meta.preferred_mc,
            preferred_loader: meta.preferred_loader,
            seq: meta.seq,
            cancel: meta.cancel,
            icon_cancel: meta.icon_cancel,
        }
    }

    fn clone_services(&self) -> Self {
        Self {
            http_client: self.http_client.clone(),
            mirror: Arc::clone(&self.mirror),
            remote_cache: self.remote_cache.clone(),
            modrinth: self.modrinth.clone(),
            instances: self.instances.clone(),
            prefetch_registry: Arc::clone(&self.prefetch_registry),
            l1_cache: Arc::clone(&self.l1_cache),
        }
    }
}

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

/// 将已就绪的项目详情与版本列表立即提交到状态实体，并触发图标预取与依赖补齐。
fn commit_immediate_detail(
    cx: &mut App,
    services: &DetailOpenServices,
    detail: ProjectDetail,
    versions: Vec<ProjectVersion>,
) {
    let icon_urls: Vec<String> = detail.icon_url.clone().into_iter().collect();
    let icon_cancel = services.modrinth.update(cx, |s, cx| {
        s.cancel_hover_prefetch_debounce();
        s.cancel_detail();
        let icon_cancel = s.reset_detail_icon_batch();
        let preferred_mc = s.search.game_version.clone();
        let preferred_loader = s.search.loader.clone();
        let project_type = s.search.project_type;
        s.reset_detail_fields();
        s.detail.cancel = None;
        s.detail.loading = false;
        apply_project_detail_to_store(
            s,
            ApplyProjectDetailParams {
                instances: &services.instances,
                project_type,
                preferred_mc: &preferred_mc,
                preferred_loader: &preferred_loader,
                detail,
                versions,
                preserve_expanded: false,
            },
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

/// 路径 A：命中悬停短期内存热槽，立即展示、写 L1 并异步单事务落盘到 SQLite。
fn try_open_from_hover_hot_slot(
    cx: &mut App,
    services: &DetailOpenServices,
    project_id: &str,
) -> bool {
    let Some(hot) = services.prefetch_registry.take_hover_hot_slot(project_id) else {
        return false;
    };
    services.l1_cache.put_project(
        project_id.to_owned(),
        Arc::clone(&hot.detail),
        hot.proj_validators.clone(),
    );
    services.l1_cache.put_versions(
        project_id.to_owned(),
        Arc::clone(&hot.versions),
        hot.vers_validators.clone(),
    );
    commit_immediate_detail(cx, services, (*hot.detail).clone(), (*hot.versions).clone());
    spawn_persist_bundle_async(
        cx,
        services.remote_cache.clone(),
        project_id.to_owned(),
        hot.detail,
        hot.proj_validators,
        hot.versions,
        hot.vers_validators,
    );
    true
}

/// 路径 B：检查社区 L1 内存热缓存（新鲜时直出；过期但完整时先展示再后台静默刷新）。
///
/// 返回 `None` 表示已完全处理完毕；返回 `Some(l1_proj_val)` 表示需要进入路径 C。
fn try_open_from_l1_cache(
    cx: &mut App,
    services: &DetailOpenServices,
    project_id: &str,
) -> Option<Option<L1Entry<ProjectDetail>>> {
    let l1_proj = services.l1_cache.get_project(project_id, PROJECT_SOFT_TTL);
    let l1_vers = services
        .l1_cache
        .get_versions(project_id, VERSIONS_SOFT_TTL);
    if l1_proj.is_fresh() && l1_vers.is_fresh() {
        if let (CacheLookup::Fresh(p), CacheLookup::Fresh(v)) = (l1_proj, l1_vers) {
            commit_immediate_detail(cx, services, (*p.value).clone(), (*v.value).clone());
        }
        return None;
    }

    let l1_proj_val = l1_proj.value().cloned();
    let l1_vers_val = l1_vers.value().cloned();

    // 若 L1 两者皆命中（至少其一已过软 TTL），先立即展示旧数据再后台静默刷新
    if let (Some(p), Some(v)) = (l1_proj_val.clone(), l1_vers_val) {
        let cancel = CancellationToken::new();
        let icon_urls: Vec<String> = p.value.icon_url.clone().into_iter().collect();
        let (preferred_mc, preferred_loader, project_type, seq, icon_cancel) =
            services.modrinth.update(cx, |s, cx| {
                s.cancel_hover_prefetch_debounce();
                let seq = s.cancel_detail();
                let icon_cancel = s.reset_detail_icon_batch();
                let preferred_mc = s.search.game_version.clone();
                let preferred_loader = s.search.loader.clone();
                let project_type = s.search.project_type;
                s.reset_detail_fields();
                s.detail.cancel = Some(cancel.clone());
                s.detail.loading = false;
                apply_project_detail_to_store(
                    s,
                    ApplyProjectDetailParams {
                        instances: &services.instances,
                        project_type,
                        preferred_mc: &preferred_mc,
                        preferred_loader: &preferred_loader,
                        detail: (*p.value).clone(),
                        versions: (*v.value).clone(),
                        preserve_expanded: false,
                    },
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

        let meta = DetailSessionMeta {
            project_id: project_id.to_owned(),
            project_type,
            preferred_mc,
            preferred_loader,
            seq,
            cancel,
            icon_cancel,
        };
        spawn_network_detail_refresh(
            cx,
            services.clone_services().into_refresh_context(meta),
            l1_lookup_to_slot(l1_proj),
            l1_lookup_to_slot(l1_vers),
            true,
        );
        return None;
    }

    Some(l1_proj_val)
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
        (
            Arc::clone(&s.prefetch.registry),
            Arc::clone(&s.prefetch.l1_cache),
        )
    };
    let services = DetailOpenServices {
        http_client,
        mirror,
        remote_cache,
        modrinth,
        instances,
        prefetch_registry,
        l1_cache,
    };

    if try_open_from_hover_hot_slot(cx, &services, &project_id) {
        return;
    }
    let Some(l1_proj_val) = try_open_from_l1_cache(cx, &services, &project_id) else {
        return;
    };
    open_from_l2_and_network(cx, services, project_id, l1_proj_val);
}

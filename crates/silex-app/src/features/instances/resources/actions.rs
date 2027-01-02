//! 实例资源自动纳管、全局库检索与已安装项目缓存保活（Pinning）异步动作。

use super::mutate;

pub(in crate::features::instances) use mutate::{
    import_local_files, install_from_global_blob, remove_resource, toggle_resource_enabled,
};

use std::collections::HashSet;

use gpui_kit::{App, AsyncApp};
use silex_content::store::{BlobSearchQuery, IndexedBlob, ResourceManager};

use crate::app::AppState;
use crate::features::instances::resources::icons::load_icons_for_blobs;
use crate::infra::runtime::TokioRuntime;

fn collect_modrinth_project_ids(blobs: &[&IndexedBlob]) -> Vec<String> {
    let mut seen = HashSet::new();
    let mut ids = Vec::new();
    for blob in blobs {
        if let Some(pid) = blob
            .modrinth_project_id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            && seen.insert(pid)
        {
            ids.push(pid.to_owned());
        }
    }
    ids
}

/// 异步执行实例资源目录自动纳管、加载合并展示视图与图标，并在后台同步已安装项目的缓存保活集合。
pub(crate) fn sync_and_load_instance(cx: &mut App, instance_id: String) {
    let (layout, resources, remote_cache, image_cache) = {
        let app = cx.global::<AppState>();
        (
            app.config.storage_layout(),
            crate::features::instances::ResourcesStoreGlobal::entity(cx),
            app.remote_cache(),
            app.image_cache(),
        )
    };
    resources.update(cx, |s, cx| {
        if s.active.active_instance_id.as_deref() != Some(instance_id.as_str()) {
            s.updates.candidates.clear();
            s.updates.dep_plan = None;
            s.maintenance.snapshots.clear();
            s.maintenance.snapshots_drawer_open = false;
            s.updates.updating_single_path = None;
            s.clear_icon_cache(cx);
            s.active.export_probe = silex_content::modpack::ExportContentProbe::default();
            s.active.active_instance_id = Some(instance_id.clone());
        }
        s.active.syncing = true;
        s.maintenance.last_error = None;
        cx.notify();
    });

    let Some(task) = TokioRuntime::spawn(cx, async move {
        tokio::task::spawn_blocking(move || -> silex_content::Result<_> {
            let export_probe =
                silex_content::modpack::probe_export_content(&layout.instance_dir(&instance_id));
            let mgr = ResourceManager::open(layout)?;
            let report = mgr.sync_instance(&instance_id)?;
            let items = mgr.list_instance_resources(&instance_id, None)?;
            let snapshots = mgr.list_instance_snapshots(&instance_id)?;
            let blobs: Vec<&IndexedBlob> = items.iter().filter_map(|v| v.blob.as_ref()).collect();
            let icons = load_icons_for_blobs(
                &mgr,
                &blobs,
                remote_cache.as_deref(),
                image_cache.as_deref(),
            );
            if let Some(cache) = remote_cache.as_deref() {
                let pinned_ids = collect_modrinth_project_ids(&blobs);
                if let Err(err) = cache.sync_pinned_projects(&pinned_ids) {
                    tracing::debug!(
                        %err,
                        count = pinned_ids.len(),
                        "failed to sync pinned modrinth projects in remote_cache"
                    );
                }
            }
            Ok((instance_id, report, items, export_probe, icons, snapshots))
        })
        .await
    }) else {
        return;
    };

    cx.spawn(async move |cx: &mut AsyncApp| {
        let outcome = task.await;
        cx.update(|cx| {
            resources.update(cx, |s, cx| {
                match outcome {
                    Ok(Ok(Ok((
                        expected_instance_id,
                        report,
                        items,
                        export_probe,
                        icons,
                        snapshots,
                    )))) => {
                        if s.active.active_instance_id.as_deref()
                            != Some(expected_instance_id.as_str())
                        {
                            return;
                        }
                        s.active.syncing = false;
                        s.active.last_sync_report = Some(report);
                        s.active.items = items;
                        s.active.export_probe = export_probe;
                        s.maintenance.snapshots = snapshots;
                        for (sha, icon) in icons {
                            s.library.icon_cache.insert_with_cx(sha, icon, cx);
                        }
                    }
                    Ok(Ok(Err(err))) => {
                        s.active.syncing = false;
                        s.maintenance.last_error = Some(err.to_string());
                    }
                    Ok(Err(err)) => {
                        s.active.syncing = false;
                        s.maintenance.last_error = Some(err.to_string());
                    }
                    Err(err) => {
                        s.active.syncing = false;
                        s.maintenance.last_error = Some(err.to_string());
                    }
                }
                cx.notify();
            });
        });
    })
    .detach();
}

/// 切回实例详情页时按当前已加载的 `items`（及展开时的全局资源库列表）异步恢复缺失图标缓存，避免重复扫描磁盘目录。
pub(crate) fn reload_active_icons(cx: &mut App) {
    let (layout, resources, remote_cache, image_cache, expected_instance_id, epoch, blobs) = {
        let app = cx.global::<AppState>();
        let Some(editing_id) = crate::features::instances::InstanceStoreGlobal::entity(cx)
            .read(cx)
            .editing_instance()
            .map(|i| i.manifest.id.clone())
        else {
            return;
        };
        let resources = crate::features::instances::ResourcesStoreGlobal::entity(cx);
        let res = resources.read(cx);
        if res.active.syncing
            || res.active.active_instance_id.as_deref() != Some(editing_id.as_str())
        {
            return;
        }
        let epoch = res.library.icon_cache_epoch;
        if res.library.icon_reload_in_flight_epoch == Some(epoch) {
            return;
        }
        let mut blobs: Vec<IndexedBlob> = res
            .active
            .items
            .iter()
            .filter_map(|v| v.blob.as_ref())
            .filter(|b| !res.library.icon_cache.contains(&b.hashes.sha256))
            .cloned()
            .collect();
        if res.library.drawer_open {
            blobs.extend(
                res.library
                    .global_blobs
                    .iter()
                    .filter(|b| !res.library.icon_cache.contains(&b.hashes.sha256))
                    .cloned(),
            );
        }
        if blobs.is_empty() {
            return;
        }
        (
            app.config.storage_layout(),
            resources,
            app.remote_cache(),
            app.image_cache(),
            editing_id,
            epoch,
            blobs,
        )
    };

    resources.update(cx, |s, _| {
        if s.library.icon_cache_epoch == epoch {
            s.library.icon_reload_in_flight_epoch = Some(epoch);
        }
    });

    let Some(task) = TokioRuntime::spawn(cx, async move {
        tokio::task::spawn_blocking(move || -> silex_content::Result<_> {
            let mgr = ResourceManager::open(layout)?;
            let refs: Vec<&IndexedBlob> = blobs.iter().collect();
            Ok(load_icons_for_blobs(
                &mgr,
                &refs,
                remote_cache.as_deref(),
                image_cache.as_deref(),
            ))
        })
        .await
    }) else {
        resources.update(cx, |s, _| {
            if s.library.icon_reload_in_flight_epoch == Some(epoch) {
                s.library.icon_reload_in_flight_epoch = None;
            }
        });
        return;
    };

    cx.spawn(async move |cx: &mut AsyncApp| {
        let outcome = task.await;
        cx.update(|cx| {
            let on_instances = cx.global::<AppState>().route == crate::app::NavRoute::Instances;
            resources.update(cx, |s, cx| {
                if s.library.icon_reload_in_flight_epoch == Some(epoch) {
                    s.library.icon_reload_in_flight_epoch = None;
                }
                if !on_instances
                    || s.library.icon_cache_epoch != epoch
                    || s.active.active_instance_id.as_deref() != Some(expected_instance_id.as_str())
                {
                    return;
                }
                if let Ok(Ok(Ok(icons))) = outcome
                    && !icons.is_empty()
                {
                    for (sha, icon) in icons {
                        s.library.icon_cache.insert_with_cx(sha, icon, cx);
                    }
                    cx.notify();
                }
            });
        });
    })
    .detach();
}

/// 检索全局 CAS 资源库供一键复用抽屉展示，并缓存图标（优先已缓存 Modrinth 项目图标，缺失回退归档内嵌图）。
pub(in crate::features::instances) fn search_global_blobs(cx: &mut App, query: BlobSearchQuery) {
    let (layout, resources, remote_cache, image_cache) = {
        let app = cx.global::<AppState>();
        (
            app.config.storage_layout(),
            crate::features::instances::ResourcesStoreGlobal::entity(cx),
            app.remote_cache(),
            app.image_cache(),
        )
    };
    resources.update(cx, |s, cx| {
        s.library.loading = true;
        cx.notify();
    });
    let Some(task) = TokioRuntime::spawn(cx, async move {
        tokio::task::spawn_blocking(move || -> silex_content::Result<_> {
            let mgr = ResourceManager::open(layout)?;
            let blobs = mgr.search_global_blobs(&query)?;
            let refs: Vec<&IndexedBlob> = blobs.iter().collect();
            let icons =
                load_icons_for_blobs(&mgr, &refs, remote_cache.as_deref(), image_cache.as_deref());
            Ok((blobs, icons))
        })
        .await
    }) else {
        return;
    };

    cx.spawn(async move |cx: &mut AsyncApp| {
        let outcome = task.await;
        cx.update(|cx| {
            resources.update(cx, |s, cx| {
                s.library.loading = false;
                if let Ok(Ok(Ok((blobs, icons)))) = outcome {
                    s.library.global_blobs = blobs;
                    for (sha, icon) in icons {
                        s.library.icon_cache.insert_with_cx(sha, icon, cx);
                    }
                }
                cx.notify();
            });
        });
    })
    .detach();
}

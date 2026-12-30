//! 实例资源启停、移除、本地导入与全局库复用写操作异步动作。

use std::path::PathBuf;

use gpui_kit::{App, AsyncApp};
use rust_i18n::t;
use silex_content::store::{BlobSearchQuery, ResourceKind, ResourceManager};

use crate::app::{AppState, ToastKind};
use crate::features::instances::resources::ResourceFilterKind;
use crate::features::instances::resources::actions::{search_global_blobs, sync_and_load_instance};
use crate::features::instances::resources::helpers::infer_import_kind;
use crate::infra::runtime::TokioRuntime;

/// 切换实例内指定资源的启用/禁用状态并同步索引。
pub(in crate::features::instances) fn toggle_resource_enabled(
    cx: &mut App,
    instance_id: String,
    relative_path: String,
    enabled: bool,
) {
    let layout = cx.global::<AppState>().config.storage_layout();
    let Some(task) = TokioRuntime::spawn(cx, async move {
        tokio::task::spawn_blocking(move || -> silex_content::Result<String> {
            let mgr = ResourceManager::open(layout)?;
            mgr.set_resource_enabled(&instance_id, &relative_path, enabled)?;
            Ok(instance_id)
        })
        .await
    }) else {
        return;
    };

    cx.spawn(async move |cx: &mut AsyncApp| {
        let outcome = task.await;
        cx.update(|cx| match outcome {
            Ok(Ok(Ok(id_for_refresh))) => sync_and_load_instance(cx, id_for_refresh),
            Ok(Ok(Err(err))) => {
                AppState::push_toast(cx, ToastKind::Error, err.to_string());
            }
            _ => {}
        });
    })
    .detach();
}

/// 移除实例内指定资源（解除硬链接并清理索引引用与关联更新候选）。
pub(in crate::features::instances) fn remove_resource(
    cx: &mut App,
    instance_id: String,
    relative_path: String,
) {
    let (layout, resources) = {
        let app = cx.global::<AppState>();
        (
            app.config.storage_layout(),
            crate::features::instances::ResourcesStoreGlobal::entity(cx),
        )
    };
    let Some(task) = TokioRuntime::spawn(cx, async move {
        tokio::task::spawn_blocking(move || -> silex_content::Result<(String, String)> {
            let mgr = ResourceManager::open(layout)?;
            mgr.remove_resource(&instance_id, &relative_path)?;
            Ok((instance_id, relative_path))
        })
        .await
    }) else {
        return;
    };

    cx.spawn(async move |cx: &mut AsyncApp| {
        let outcome = task.await;
        cx.update(|cx| match outcome {
            Ok(Ok(Ok((id_for_refresh, rel_for_updates)))) => {
                resources.update(cx, |s, cx| {
                    s.updates
                        .candidates
                        .retain(|cand| cand.reference.relative_path != rel_for_updates);
                    cx.notify();
                });
                sync_and_load_instance(cx, id_for_refresh);
                AppState::push_toast(
                    cx,
                    ToastKind::Info,
                    t!("versions.content_removed_toast").to_string(),
                );
            }
            Ok(Ok(Err(err))) => {
                AppState::push_toast(cx, ToastKind::Error, err.to_string());
            }
            _ => {}
        });
    })
    .detach();
}

/// 批量导入本地文件入库全局 CAS 并硬链接挂载至目标实例。
pub(in crate::features::instances) fn import_local_files(
    cx: &mut App,
    instance_id: String,
    paths: Vec<PathBuf>,
    active_filter: ResourceFilterKind,
) {
    if paths.is_empty() {
        return;
    }
    let (layout, resources) = {
        let app = cx.global::<AppState>();
        (
            app.config.storage_layout(),
            crate::features::instances::ResourcesStoreGlobal::entity(cx),
        )
    };
    let Some(task) = TokioRuntime::spawn(cx, async move {
        tokio::task::spawn_blocking(
            move || -> silex_content::Result<(usize, Option<String>, String)> {
                let mgr = ResourceManager::open(layout)?;
                let mut imported = 0usize;
                let mut first_err = None;
                for path in paths {
                    let file_name = path
                        .file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_else(|| "resource.jar".to_owned());
                    let res = mgr.ingest_file(&path, None).and_then(|(blob, _)| {
                        let kind = infer_import_kind(blob.metadata.kind, &file_name, active_filter);
                        mgr.install_from_blob(&instance_id, &blob.hashes.sha256, &file_name, kind)
                    });
                    match res {
                        Ok(_) => imported += 1,
                        Err(err) => {
                            if first_err.is_none() {
                                first_err = Some(err.to_string());
                            }
                        }
                    }
                }
                Ok((imported, first_err, instance_id))
            },
        )
        .await
    }) else {
        return;
    };

    cx.spawn(async move |cx: &mut AsyncApp| {
        let outcome = task.await;
        cx.update(|cx| match outcome {
            Ok(Ok(Ok((count, err, id_for_refresh)))) => {
                if count > 0 {
                    sync_and_load_instance(cx, id_for_refresh);
                    if resources.read(cx).library.drawer_open {
                        search_global_blobs(cx, BlobSearchQuery::default());
                    }
                    AppState::push_toast(
                        cx,
                        ToastKind::Success,
                        t!("versions.content_imported_toast", count = count).to_string(),
                    );
                }
                if let Some(msg) = err {
                    AppState::push_toast(cx, ToastKind::Error, msg);
                }
            }
            Ok(Ok(Err(err))) => {
                AppState::push_toast(cx, ToastKind::Error, err.to_string());
            }
            _ => {}
        });
    })
    .detach();
}

/// 从全局资源库一键复用指定 `sha256` 到目标实例。
pub(in crate::features::instances) fn install_from_global_blob(
    cx: &mut App,
    instance_id: String,
    sha256: String,
    file_name: String,
    display_name: String,
    kind: ResourceKind,
) {
    let layout = cx.global::<AppState>().config.storage_layout();
    let Some(task) = TokioRuntime::spawn(cx, async move {
        tokio::task::spawn_blocking(move || -> silex_content::Result<String> {
            let mgr = ResourceManager::open(layout)?;
            mgr.install_from_blob(&instance_id, &sha256, &file_name, kind)?;
            Ok(instance_id)
        })
        .await
    }) else {
        return;
    };

    cx.spawn(async move |cx: &mut AsyncApp| {
        let outcome = task.await;
        cx.update(|cx| match outcome {
            Ok(Ok(Ok(id_for_refresh))) => {
                sync_and_load_instance(cx, id_for_refresh);
                AppState::push_toast(
                    cx,
                    ToastKind::Success,
                    t!("versions.library_reused_toast", name = display_name).to_string(),
                );
            }
            Ok(Ok(Err(err))) => {
                AppState::push_toast(cx, ToastKind::Error, err.to_string());
            }
            _ => {}
        });
    })
    .detach();
}

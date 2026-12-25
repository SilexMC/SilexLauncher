//! 实例资源自动纳管、启停/移除、本地导入与全局复用异步动作。

use std::path::PathBuf;

use gpui_kit::{App, AsyncApp};
use silex_content::store::{BlobSearchQuery, ResourceKind, ResourceManager};

use crate::runtime::TokioRuntime;
use crate::state::{AppState, ToastKind};

/// 异步执行实例资源目录自动纳管并加载合并展示视图。
pub(crate) fn sync_and_load_instance(cx: &mut App, instance_id: String) {
    let (layout, resources) = {
        let app = cx.global::<AppState>();
        (app.config.storage_layout(), app.resources.clone())
    };
    resources.update(cx, |s, cx| {
        if s.active_instance_id.as_deref() != Some(instance_id.as_str()) {
            s.updates.clear();
            s.active_instance_id = Some(instance_id.clone());
        }
        s.syncing = true;
        s.last_error = None;
        cx.notify();
    });

    let Some(task) = TokioRuntime::spawn(cx, async move {
        tokio::task::spawn_blocking(move || -> silex_content::Result<_> {
            let mgr = ResourceManager::open(layout)?;
            let report = mgr.sync_instance(&instance_id)?;
            let items = mgr.list_instance_resources(&instance_id, None)?;
            Ok((report, items))
        })
        .await
    }) else {
        return;
    };

    cx.spawn(async move |cx: &mut AsyncApp| {
        let outcome = task.await;
        cx.update(|cx| {
            resources.update(cx, |s, cx| {
                s.syncing = false;
                match outcome {
                    Ok(Ok(Ok((report, items)))) => {
                        s.last_sync_report = Some(report);
                        s.items = items;
                    }
                    Ok(Ok(Err(err))) => s.last_error = Some(err.to_string()),
                    Ok(Err(err)) => s.last_error = Some(err.to_string()),
                    Err(err) => s.last_error = Some(err.to_string()),
                }
                cx.notify();
            });
        });
    })
    .detach();
}

/// 切换实例内指定资源的启用/禁用状态并同步索引。
pub(crate) fn toggle_resource_enabled(
    cx: &mut App,
    instance_id: String,
    relative_path: String,
    enabled: bool,
) {
    let layout = cx.global::<AppState>().config.storage_layout();
    let id_for_refresh = instance_id.clone();
    let Some(task) = TokioRuntime::spawn(cx, async move {
        tokio::task::spawn_blocking(move || -> silex_content::Result<_> {
            let mgr = ResourceManager::open(layout)?;
            mgr.set_resource_enabled(&instance_id, &relative_path, enabled)
        })
        .await
    }) else {
        return;
    };

    cx.spawn(async move |cx: &mut AsyncApp| {
        let outcome = task.await;
        cx.update(|cx| match outcome {
            Ok(Ok(Ok(_))) => sync_and_load_instance(cx, id_for_refresh),
            Ok(Ok(Err(err))) => {
                AppState::push_toast(cx, ToastKind::Error, err.to_string());
            }
            _ => {}
        });
    })
    .detach();
}

/// 移除实例内指定资源（解除硬链接并清理索引引用）。
pub(crate) fn remove_resource(cx: &mut App, instance_id: String, relative_path: String) {
    let layout = cx.global::<AppState>().config.storage_layout();
    let id_for_refresh = instance_id.clone();
    let Some(task) = TokioRuntime::spawn(cx, async move {
        tokio::task::spawn_blocking(move || -> silex_content::Result<_> {
            let mgr = ResourceManager::open(layout)?;
            mgr.remove_resource(&instance_id, &relative_path)
        })
        .await
    }) else {
        return;
    };

    cx.spawn(async move |cx: &mut AsyncApp| {
        let outcome = task.await;
        cx.update(|cx| match outcome {
            Ok(Ok(Ok(_))) => sync_and_load_instance(cx, id_for_refresh),
            Ok(Ok(Err(err))) => {
                AppState::push_toast(cx, ToastKind::Error, err.to_string());
            }
            _ => {}
        });
    })
    .detach();
}

/// 导入本地文件入库全局 CAS 并硬链接挂载至目标实例。
#[allow(dead_code)]
pub(crate) fn import_local_file(
    cx: &mut App,
    instance_id: String,
    source_path: PathBuf,
    kind: ResourceKind,
) {
    let layout = cx.global::<AppState>().config.storage_layout();
    let id_for_refresh = instance_id.clone();
    let Some(task) = TokioRuntime::spawn(cx, async move {
        tokio::task::spawn_blocking(move || -> silex_content::Result<_> {
            let mgr = ResourceManager::open(layout)?;
            let file_name = source_path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| "resource.jar".to_owned());
            let (blob, _) = mgr.ingest_file(&source_path, Some(kind))?;
            mgr.install_from_blob(&instance_id, &blob.hashes.sha256, &file_name, kind)
        })
        .await
    }) else {
        return;
    };

    cx.spawn(async move |cx: &mut AsyncApp| {
        let outcome = task.await;
        cx.update(|cx| match outcome {
            Ok(Ok(Ok(_))) => sync_and_load_instance(cx, id_for_refresh),
            Ok(Ok(Err(err))) => {
                AppState::push_toast(cx, ToastKind::Error, err.to_string());
            }
            _ => {}
        });
    })
    .detach();
}

/// 从全局资源库一键复用指定 `sha256` 到目标实例。
#[allow(dead_code)]
pub(crate) fn install_from_global_blob(
    cx: &mut App,
    instance_id: String,
    sha256: String,
    file_name: String,
    kind: ResourceKind,
) {
    let layout = cx.global::<AppState>().config.storage_layout();
    let id_for_refresh = instance_id.clone();
    let Some(task) = TokioRuntime::spawn(cx, async move {
        tokio::task::spawn_blocking(move || -> silex_content::Result<_> {
            let mgr = ResourceManager::open(layout)?;
            mgr.install_from_blob(&instance_id, &sha256, &file_name, kind)
        })
        .await
    }) else {
        return;
    };

    cx.spawn(async move |cx: &mut AsyncApp| {
        let outcome = task.await;
        cx.update(|cx| match outcome {
            Ok(Ok(Ok(_))) => sync_and_load_instance(cx, id_for_refresh),
            Ok(Ok(Err(err))) => {
                AppState::push_toast(cx, ToastKind::Error, err.to_string());
            }
            _ => {}
        });
    })
    .detach();
}

/// 检索全局 CAS 资源库供一键复用抽屉展示。
#[allow(dead_code)]
pub(crate) fn search_global_blobs(cx: &mut App, query: BlobSearchQuery) {
    let (layout, resources) = {
        let app = cx.global::<AppState>();
        (app.config.storage_layout(), app.resources.clone())
    };
    let Some(task) = TokioRuntime::spawn(cx, async move {
        tokio::task::spawn_blocking(move || -> silex_content::Result<_> {
            let mgr = ResourceManager::open(layout)?;
            mgr.search_global_blobs(&query)
        })
        .await
    }) else {
        return;
    };

    cx.spawn(async move |cx: &mut AsyncApp| {
        if let Ok(Ok(Ok(blobs))) = task.await {
            cx.update(|cx| {
                resources.update(cx, |s, cx| {
                    s.global_blobs = blobs;
                    cx.notify();
                });
            });
        }
    })
    .detach();
}

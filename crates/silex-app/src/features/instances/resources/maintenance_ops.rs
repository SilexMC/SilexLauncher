//! 全局资源库统计、孤儿垃圾回收（GC）与实例快照回滚/删除动作。

use gpui_kit::{App, AsyncApp};
use rust_i18n::t;
use silex_content::store::{BlobSearchQuery, ResourceManager};

use crate::app::{AppState, ToastKind};
use crate::features::instances::resources::actions::{search_global_blobs, sync_and_load_instance};
use crate::infra::runtime::TokioRuntime;
use crate::ui::format::format_file_size;

/// 刷新全局内容寻址资源库（`resources/blobs/`）的占用与孤儿统计。
pub(crate) fn refresh_library_stats(cx: &mut App) {
    let (layout, resources) = {
        let app = cx.global::<AppState>();
        (
            app.config.storage_layout(),
            crate::features::instances::ResourcesStoreGlobal::entity(cx),
        )
    };
    resources.update(cx, |s, cx| {
        s.library.stats_loading = true;
        cx.notify();
    });

    let Some(task) = TokioRuntime::spawn(cx, async move {
        tokio::task::spawn_blocking(move || -> silex_content::Result<_> {
            let mgr = ResourceManager::open(layout)?;
            mgr.storage_stats()
        })
        .await
    }) else {
        return;
    };

    cx.spawn(async move |cx: &mut AsyncApp| {
        let outcome = task.await;
        cx.update(|cx| {
            resources.update(cx, |s, cx| {
                s.library.stats_loading = false;
                if let Ok(Ok(Ok(stats))) = outcome {
                    s.library.stats = Some(stats);
                }
                cx.notify();
            });
        });
    })
    .detach();
}

/// 执行全局资源库孤儿垃圾回收（GC）。
pub(crate) fn run_garbage_collection(cx: &mut App) {
    let (layout, resources) = {
        let app = cx.global::<AppState>();
        (
            app.config.storage_layout(),
            crate::features::instances::ResourcesStoreGlobal::entity(cx),
        )
    };
    resources.update(cx, |s, cx| {
        s.maintenance.gc_running = true;
        cx.notify();
    });

    let Some(task) = TokioRuntime::spawn(cx, async move {
        tokio::task::spawn_blocking(move || -> silex_content::Result<_> {
            let mgr = ResourceManager::open(layout)?;
            mgr.collect_garbage()
        })
        .await
    }) else {
        return;
    };

    cx.spawn(async move |cx: &mut AsyncApp| {
        let outcome = task.await;
        cx.update(|cx| {
            let mut refresh_library = false;
            let mut summary = None;
            let mut err_msg = None;
            resources.update(cx, |s, cx| {
                s.maintenance.gc_running = false;
                match outcome {
                    Ok(Ok(Ok(report))) => {
                        summary = Some((report.removed_blobs, report.freed_bytes));
                        s.maintenance.last_gc_report = Some(report);
                        refresh_library = s.library.drawer_open;
                    }
                    Ok(Ok(Err(err))) => {
                        err_msg = Some(err.to_string());
                    }
                    _ => {}
                }
                cx.notify();
            });
            if let Some((removed_blobs, freed_bytes)) = summary {
                if refresh_library {
                    search_global_blobs(cx, BlobSearchQuery::default());
                }
                refresh_library_stats(cx);
                if removed_blobs == 0 {
                    AppState::push_toast(
                        cx,
                        ToastKind::Info,
                        t!("versions.gc_none_toast").to_string(),
                    );
                } else {
                    let size = format_file_size(freed_bytes);
                    AppState::push_toast(
                        cx,
                        ToastKind::Success,
                        t!("versions.gc_done_toast", count = removed_blobs, size = size)
                            .to_string(),
                    );
                }
            } else if let Some(msg) = err_msg {
                AppState::push_toast(cx, ToastKind::Error, msg);
            }
        });
    })
    .detach();
}

/// 将指定实例的受管资源一键回滚到选定的历史快照。
pub(in crate::features::instances) fn rollback_instance_snapshot(
    cx: &mut App,
    instance_id: String,
    snapshot_id: String,
) {
    let (layout, resources) = {
        let app = cx.global::<AppState>();
        (
            app.config.storage_layout(),
            crate::features::instances::ResourcesStoreGlobal::entity(cx),
        )
    };
    {
        let st = resources.read(cx);
        if st.updates.updating
            || st.updates.updating_single_path.is_some()
            || st.maintenance.rolling_back
        {
            return;
        }
    }

    resources.update(cx, |s, cx| {
        s.maintenance.rolling_back = true;
        s.maintenance.last_error = None;
        cx.notify();
    });

    let Some(task) = TokioRuntime::spawn(cx, async move {
        tokio::task::spawn_blocking(move || -> silex_content::Result<_> {
            let mgr = ResourceManager::open(layout)?;
            let report = mgr.rollback_instance_snapshot(&instance_id, &snapshot_id)?;
            Ok((report, instance_id))
        })
        .await
    }) else {
        return;
    };

    cx.spawn(async move |cx: &mut AsyncApp| {
        let outcome = task.await;
        cx.update(|cx| {
            resources.update(cx, |s, cx| {
                s.maintenance.rolling_back = false;
                match &outcome {
                    Ok(Ok(Ok(_))) => {
                        s.updates.candidates.clear();
                        s.updates.dep_plan = None;
                    }
                    Ok(Ok(Err(err))) => s.maintenance.last_error = Some(err.to_string()),
                    Ok(Err(err)) => s.maintenance.last_error = Some(err.to_string()),
                    Err(err) => s.maintenance.last_error = Some(err.to_string()),
                }
                cx.notify();
            });
            match outcome {
                Ok(Ok(Ok((report, instance_id)))) => {
                    sync_and_load_instance(cx, instance_id);
                    AppState::push_toast(
                        cx,
                        ToastKind::Success,
                        t!(
                            "versions.snapshot_rollback_done_toast",
                            restored = report.restored,
                            removed = report.removed
                        )
                        .to_string(),
                    );
                }
                Ok(Ok(Err(err))) => {
                    AppState::push_toast(cx, ToastKind::Error, err.to_string());
                }
                Ok(Err(err)) => {
                    AppState::push_toast(cx, ToastKind::Error, err.to_string());
                }
                Err(err) => {
                    AppState::push_toast(cx, ToastKind::Error, err.to_string());
                }
            }
        });
    })
    .detach();
}

/// 删除单条实例快照并刷新当前实例快照列表。
pub(in crate::features::instances) fn delete_instance_snapshot(
    cx: &mut App,
    instance_id: String,
    snapshot_id: String,
) {
    let (layout, resources) = {
        let app = cx.global::<AppState>();
        (
            app.config.storage_layout(),
            crate::features::instances::ResourcesStoreGlobal::entity(cx),
        )
    };
    let Some(task) = TokioRuntime::spawn(cx, async move {
        tokio::task::spawn_blocking(move || -> silex_content::Result<_> {
            let mgr = ResourceManager::open(layout)?;
            let deleted = mgr.delete_instance_snapshot(&snapshot_id)?;
            let snapshots = mgr.list_instance_snapshots(&instance_id)?;
            Ok((deleted, snapshots, instance_id))
        })
        .await
    }) else {
        return;
    };

    cx.spawn(async move |cx: &mut AsyncApp| {
        let outcome = task.await;
        cx.update(|cx| match outcome {
            Ok(Ok(Ok((deleted, snapshots, expected_instance_id)))) => {
                resources.update(cx, |s, cx| {
                    if s.active.active_instance_id.as_deref() == Some(expected_instance_id.as_str())
                    {
                        s.maintenance.snapshots = snapshots;
                        if s.maintenance.snapshots.is_empty() {
                            s.maintenance.snapshots_drawer_open = false;
                        }
                        cx.notify();
                    }
                });
                if deleted {
                    AppState::push_toast(
                        cx,
                        ToastKind::Info,
                        t!("versions.snapshot_deleted_toast").to_string(),
                    );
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

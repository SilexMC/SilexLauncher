//! Modrinth 更新检查、写时复制批量/单项应用与全局孤儿垃圾回收动作。

use gpui_kit::{App, AsyncApp};
use rust_i18n::t;
use silex_content::modrinth::{
    ModrinthClient, ModrinthInstaller, ResourceUpdateCandidate, UpdateDependencyPlan,
};
use silex_content::store::{BlobSearchQuery, ResourceManager, SnapshotReason};
use silex_core::instance::{InstanceManager, LoaderKind};
use silex_core::net::{HttpClientOptions, build_http_client};
use tokio_util::sync::CancellationToken;

use crate::infra::runtime::TokioRuntime;
use crate::infra::runtime::throttle::{
    DEFAULT_MAX_BATCH_SIZE, DEFAULT_THROTTLE_INTERVAL, throttled_channel,
};
use crate::state::downloads::community::format_file_size;
use crate::state::instances::resources::actions::{search_global_blobs, sync_and_load_instance};
use crate::state::{AppState, ToastKind};

/// 批量检查实例内 Modrinth 资源的可用更新。
pub(crate) fn check_instance_updates(cx: &mut App, instance_id: String) {
    let (config, resources) = {
        let app = cx.global::<AppState>();
        (app.config.clone(), app.resources.clone())
    };
    let layout = config.storage_layout();
    resources.update(cx, |s, cx| {
        s.checking_updates = true;
        s.last_error = None;
        cx.notify();
    });

    let Some(task) = TokioRuntime::spawn(cx, async move {
        let record = InstanceManager::new(layout.clone()).get(&instance_id)?;
        let loader_str = match record.manifest.loader.kind {
            LoaderKind::Fabric => Some("fabric"),
            LoaderKind::NeoForge => Some("neoforge"),
            LoaderKind::Forge => Some("forge"),
            _ => None,
        };
        let client = build_http_client(&HttpClientOptions::from_app_config(&config))?;
        let mgr = ResourceManager::open(layout)?;
        let installer = ModrinthInstaller::new(ModrinthClient::new(client), mgr);
        let candidates = installer
            .check_instance_updates(
                &instance_id,
                None,
                &record.manifest.mc_version,
                loader_str,
                CancellationToken::new(),
            )
            .await?;
        let dep_plan = if candidates.is_empty() {
            None
        } else {
            match installer
                .plan_update_dependencies(
                    &instance_id,
                    &candidates,
                    &record.manifest.mc_version,
                    loader_str,
                    CancellationToken::new(),
                )
                .await
            {
                Ok(plan) => Some(plan),
                Err(err) => {
                    tracing::warn!(%err, %instance_id, "pre-update dependency precheck failed");
                    None
                }
            }
        };
        Ok::<
            (Vec<ResourceUpdateCandidate>, Option<UpdateDependencyPlan>),
            silex_content::ContentError,
        >((candidates, dep_plan))
    }) else {
        return;
    };

    cx.spawn(async move |cx: &mut AsyncApp| {
        let outcome = task.await;
        cx.update(|cx| {
            let mut found_count = None;
            resources.update(cx, |s, cx| {
                s.checking_updates = false;
                match outcome {
                    Ok(Ok((candidates, dep_plan))) => {
                        found_count = Some(candidates.len());
                        s.updates = candidates;
                        s.update_dep_plan = dep_plan;
                    }
                    Ok(Err(err)) => s.last_error = Some(err.to_string()),
                    Err(err) => s.last_error = Some(err.to_string()),
                }
                cx.notify();
            });
            if let Some(count) = found_count {
                let msg = if count == 0 {
                    t!("versions.updates_up_to_date").to_string()
                } else {
                    t!("versions.updates_found_toast", count = count).to_string()
                };
                AppState::push_toast(cx, ToastKind::Info, msg);
            }
        });
    })
    .detach();
}

/// 更新单条指定的 Modrinth 资源（写时复制替换，不污染其他实例）。
pub(crate) fn apply_single_update(
    cx: &mut App,
    instance_id: String,
    candidate: ResourceUpdateCandidate,
) {
    let (config, resources) = {
        let app = cx.global::<AppState>();
        (app.config.clone(), app.resources.clone())
    };
    {
        let st = resources.read(cx);
        if st.updating || st.updating_single_path.is_some() {
            return;
        }
    }

    let rel_path = candidate.reference.relative_path.clone();
    let layout = config.storage_layout();
    resources.update(cx, |s, cx| {
        s.updating_single_path = Some(rel_path.clone());
        s.last_error = None;
        cx.notify();
    });

    let Some(task) = TokioRuntime::spawn(cx, async move {
        let client = build_http_client(&HttpClientOptions::from_app_config(&config))?;
        let mgr = ResourceManager::open(layout)?;
        let installer = ModrinthInstaller::new(ModrinthClient::new(client), mgr);
        installer
            .apply_update(&candidate, CancellationToken::new())
            .await
    }) else {
        return;
    };

    cx.spawn(async move |cx: &mut AsyncApp| {
        let outcome = task.await;
        cx.update(|cx| {
            resources.update(cx, |s, cx| {
                s.updating_single_path = None;
                match &outcome {
                    Ok(Ok(_)) => {
                        s.updates
                            .retain(|cand| cand.reference.relative_path != rel_path);
                    }
                    Ok(Err(err)) => s.last_error = Some(err.to_string()),
                    Err(err) => s.last_error = Some(err.to_string()),
                }
                cx.notify();
            });
            match outcome {
                Ok(Ok(_)) => {
                    sync_and_load_instance(cx, instance_id);
                    AppState::push_toast(
                        cx,
                        ToastKind::Success,
                        t!("versions.updates_applied_toast", count = 1).to_string(),
                    );
                }
                Ok(Err(err)) => {
                    AppState::push_toast(cx, ToastKind::Error, err.to_string());
                }
                _ => {}
            }
        });
    })
    .detach();
}

/// 批量应用已检测到的 Modrinth 更新（写时复制替换，不污染其他实例）。
pub(crate) fn apply_instance_updates(cx: &mut App, instance_id: String) {
    let (config, resources) = {
        let app = cx.global::<AppState>();
        (app.config.clone(), app.resources.clone())
    };
    let (candidates, dep_plan) = {
        let st = resources.read(cx);
        if st.updating
            || st.updating_single_path.is_some()
            || st.rolling_back
            || st.updates.is_empty()
        {
            return;
        }
        (st.updates.clone(), st.update_dep_plan.clone())
    };

    let layout = config.storage_layout();
    let inst_id_for_task = instance_id.clone();
    resources.update(cx, |s, cx| {
        s.updating = true;
        s.last_error = None;
        cx.notify();
    });

    let (tx, mut rx) = throttled_channel::<String>(128);
    let Some(task) = TokioRuntime::spawn(cx, async move {
        let client = build_http_client(&HttpClientOptions::from_app_config(&config))?;
        let mgr = ResourceManager::open(layout)?;
        // 批量更新前自动创建实例快照，保障可一键无损回滚
        mgr.create_instance_snapshot(&inst_id_for_task, SnapshotReason::BatchUpdate)?;
        let installer = ModrinthInstaller::new(ModrinthClient::new(client), mgr);

        let mut installed_deps = 0usize;
        if let Some(plan) = dep_plan.as_ref()
            && !plan.missing_dependencies.is_empty()
        {
            let deps = installer
                .install_update_dependencies(&inst_id_for_task, plan, CancellationToken::new())
                .await?;
            installed_deps = deps.len();
            for item in &deps {
                let _ = tx.try_send(item.file_name.clone());
            }
        }

        let mut updated = 0usize;
        for cand in &candidates {
            let _ = installer
                .apply_update(cand, CancellationToken::new())
                .await?;
            updated += 1;
            let _ = tx.try_send(cand.latest_file.filename.clone());
        }
        Ok::<(usize, usize), silex_content::ContentError>((updated, installed_deps))
    }) else {
        return;
    };

    let resources_for_pump = resources.clone();
    cx.spawn(async move |cx: &mut AsyncApp| {
        let executor = cx.background_executor().clone();
        while let Some(_batch) = rx
            .recv_batch(&executor, DEFAULT_THROTTLE_INTERVAL, DEFAULT_MAX_BATCH_SIZE)
            .await
        {
            cx.update(|cx| {
                resources_for_pump.update(cx, |_, cx| cx.notify());
            });
        }
    })
    .detach();

    cx.spawn(async move |cx: &mut AsyncApp| {
        let outcome = task.await;
        cx.update(|cx| {
            resources.update(cx, |s, cx| {
                s.updating = false;
                if matches!(outcome, Ok(Ok(_))) {
                    s.updates.clear();
                    s.update_dep_plan = None;
                } else if let Ok(Err(err)) = &outcome {
                    s.last_error = Some(err.to_string());
                }
                cx.notify();
            });
            match outcome {
                Ok(Ok((count, deps_count))) => {
                    sync_and_load_instance(cx, instance_id);
                    let msg = if deps_count > 0 {
                        t!(
                            "versions.updates_applied_with_deps_toast",
                            count = count,
                            deps = deps_count
                        )
                        .to_string()
                    } else {
                        t!("versions.updates_applied_toast", count = count).to_string()
                    };
                    AppState::push_toast(cx, ToastKind::Success, msg);
                }
                Ok(Err(err)) => {
                    AppState::push_toast(cx, ToastKind::Error, err.to_string());
                }
                _ => {}
            }
        });
    })
    .detach();
}

/// 刷新全局内容寻址资源库（`resources/blobs/`）的占用与孤儿统计。
pub(crate) fn refresh_library_stats(cx: &mut App) {
    let (layout, resources) = {
        let app = cx.global::<AppState>();
        (app.config.storage_layout(), app.resources.clone())
    };
    resources.update(cx, |s, cx| {
        s.library_stats_loading = true;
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
                s.library_stats_loading = false;
                if let Ok(Ok(Ok(stats))) = outcome {
                    s.library_stats = Some(stats);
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
        (app.config.storage_layout(), app.resources.clone())
    };
    resources.update(cx, |s, cx| {
        s.gc_running = true;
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
            resources.update(cx, |s, cx| {
                s.gc_running = false;
                if let Ok(Ok(Ok(report))) = &outcome {
                    s.last_gc_report = Some(report.clone());
                    refresh_library = s.library_drawer_open;
                }
                cx.notify();
            });
            match outcome {
                Ok(Ok(Ok(report))) => {
                    if refresh_library {
                        search_global_blobs(cx, BlobSearchQuery::default());
                    }
                    refresh_library_stats(cx);
                    if report.removed_blobs == 0 {
                        AppState::push_toast(
                            cx,
                            ToastKind::Info,
                            t!("versions.gc_none_toast").to_string(),
                        );
                    } else {
                        let size = format_file_size(report.freed_bytes);
                        AppState::push_toast(
                            cx,
                            ToastKind::Success,
                            t!(
                                "versions.gc_done_toast",
                                count = report.removed_blobs,
                                size = size
                            )
                            .to_string(),
                        );
                    }
                }
                Ok(Ok(Err(err))) => {
                    AppState::push_toast(cx, ToastKind::Error, err.to_string());
                }
                _ => {}
            }
        });
    })
    .detach();
}

/// 将指定实例的受管资源一键回滚到选定的历史快照。
pub(crate) fn rollback_instance_snapshot(cx: &mut App, instance_id: String, snapshot_id: String) {
    let (layout, resources) = {
        let app = cx.global::<AppState>();
        (app.config.storage_layout(), app.resources.clone())
    };
    {
        let st = resources.read(cx);
        if st.updating || st.updating_single_path.is_some() || st.rolling_back {
            return;
        }
    }

    resources.update(cx, |s, cx| {
        s.rolling_back = true;
        s.last_error = None;
        cx.notify();
    });

    let inst_id_for_task = instance_id.clone();
    let Some(task) = TokioRuntime::spawn(cx, async move {
        tokio::task::spawn_blocking(move || -> silex_content::Result<_> {
            let mgr = ResourceManager::open(layout)?;
            mgr.rollback_instance_snapshot(&inst_id_for_task, &snapshot_id)
        })
        .await
    }) else {
        return;
    };

    cx.spawn(async move |cx: &mut AsyncApp| {
        let outcome = task.await;
        cx.update(|cx| {
            resources.update(cx, |s, cx| {
                s.rolling_back = false;
                match &outcome {
                    Ok(Ok(Ok(_))) => {
                        s.updates.clear();
                        s.update_dep_plan = None;
                    }
                    Ok(Ok(Err(err))) => s.last_error = Some(err.to_string()),
                    Ok(Err(err)) => s.last_error = Some(err.to_string()),
                    Err(err) => s.last_error = Some(err.to_string()),
                }
                cx.notify();
            });
            match outcome {
                Ok(Ok(Ok(report))) => {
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
pub(crate) fn delete_instance_snapshot(cx: &mut App, instance_id: String, snapshot_id: String) {
    let (layout, resources) = {
        let app = cx.global::<AppState>();
        (app.config.storage_layout(), app.resources.clone())
    };
    let expected_instance_id = instance_id.clone();

    let Some(task) = TokioRuntime::spawn(cx, async move {
        tokio::task::spawn_blocking(move || -> silex_content::Result<_> {
            let mgr = ResourceManager::open(layout)?;
            let deleted = mgr.delete_instance_snapshot(&snapshot_id)?;
            let snapshots = mgr.list_instance_snapshots(&instance_id)?;
            Ok((deleted, snapshots))
        })
        .await
    }) else {
        return;
    };

    cx.spawn(async move |cx: &mut AsyncApp| {
        let outcome = task.await;
        cx.update(|cx| match outcome {
            Ok(Ok(Ok((deleted, snapshots)))) => {
                resources.update(cx, |s, cx| {
                    if s.active_instance_id.as_deref() == Some(expected_instance_id.as_str()) {
                        s.snapshots = snapshots;
                        if s.snapshots.is_empty() {
                            s.snapshots_drawer_open = false;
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

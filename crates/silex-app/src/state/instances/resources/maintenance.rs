//! Modrinth 更新检查、写时复制批量/单项应用与全局孤儿垃圾回收动作。

use gpui_kit::{App, AsyncApp};
use rust_i18n::t;
use silex_content::modrinth::{ModrinthClient, ModrinthInstaller, ResourceUpdateCandidate};
use silex_content::store::{BlobSearchQuery, ResourceManager};
use silex_core::instance::{InstanceManager, LoaderKind};
use silex_core::net::{HttpClientOptions, build_http_client};
use tokio_util::sync::CancellationToken;

use crate::runtime::TokioRuntime;
use crate::runtime::throttle::{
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
        installer
            .check_instance_updates(
                &instance_id,
                None,
                &record.manifest.mc_version,
                loader_str,
                CancellationToken::new(),
            )
            .await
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
                    Ok(Ok(candidates)) => {
                        found_count = Some(candidates.len());
                        s.updates = candidates;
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
    let candidates = {
        let st = resources.read(cx);
        if st.updating || st.updating_single_path.is_some() || st.updates.is_empty() {
            return;
        }
        st.updates.clone()
    };

    let layout = config.storage_layout();
    resources.update(cx, |s, cx| {
        s.updating = true;
        s.last_error = None;
        cx.notify();
    });

    let (tx, mut rx) = throttled_channel::<String>(128);
    let Some(task) = TokioRuntime::spawn(cx, async move {
        let client = build_http_client(&HttpClientOptions::from_app_config(&config))?;
        let mgr = ResourceManager::open(layout)?;
        let installer = ModrinthInstaller::new(ModrinthClient::new(client), mgr);
        let mut updated = 0usize;
        for cand in &candidates {
            let _ = installer
                .apply_update(cand, CancellationToken::new())
                .await?;
            updated += 1;
            let _ = tx.try_send(cand.latest_file.filename.clone());
        }
        Ok::<usize, silex_content::ContentError>(updated)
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
                } else if let Ok(Err(err)) = &outcome {
                    s.last_error = Some(err.to_string());
                }
                cx.notify();
            });
            match outcome {
                Ok(Ok(count)) => {
                    sync_and_load_instance(cx, instance_id);
                    AppState::push_toast(
                        cx,
                        ToastKind::Success,
                        t!("versions.updates_applied_toast", count = count).to_string(),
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

//! Modrinth 更新检查、写时复制批量应用与全局孤儿垃圾回收动作。

use gpui_kit::{App, AsyncApp};
use rust_i18n::t;
use silex_content::modrinth::{ModrinthClient, ModrinthInstaller};
use silex_content::store::ResourceManager;
use silex_core::instance::{InstanceManager, LoaderKind};
use silex_core::net::{HttpClientOptions, build_http_client};
use tokio_util::sync::CancellationToken;

use crate::runtime::TokioRuntime;
use crate::state::resources::actions::sync_and_load_instance;
use crate::state::throttle::{
    DEFAULT_MAX_BATCH_SIZE, DEFAULT_THROTTLE_INTERVAL, throttled_channel,
};
use crate::state::{AppState, ToastKind};

/// 批量检查实例内 Modrinth 资源的可用更新。
#[allow(dead_code)]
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
            resources.update(cx, |s, cx| {
                s.checking_updates = false;
                match outcome {
                    Ok(Ok(candidates)) => s.updates = candidates,
                    Ok(Err(err)) => s.last_error = Some(err.to_string()),
                    Err(err) => s.last_error = Some(err.to_string()),
                }
                cx.notify();
            });
        });
    })
    .detach();
}

/// 批量应用已检测到的 Modrinth 更新（写时复制替换，不污染其他实例）。
#[allow(dead_code)]
pub(crate) fn apply_instance_updates(cx: &mut App, instance_id: String) {
    let (config, resources) = {
        let app = cx.global::<AppState>();
        (app.config.clone(), app.resources.clone())
    };
    let candidates = resources.read(cx).updates.clone();
    if candidates.is_empty() {
        return;
    }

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
        while let Some(_batch) = rx
            .recv_batch(DEFAULT_THROTTLE_INTERVAL, DEFAULT_MAX_BATCH_SIZE)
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
                        format!("{}: {count}", t!("versions.tab_content")),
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

/// 执行全局资源库孤儿垃圾回收（GC）。
#[allow(dead_code)]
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
            resources.update(cx, |s, cx| {
                s.gc_running = false;
                if let Ok(Ok(Ok(report))) = &outcome {
                    s.last_gc_report = Some(report.clone());
                }
                cx.notify();
            });
            match outcome {
                Ok(Ok(Ok(report))) => {
                    AppState::push_toast(
                        cx,
                        ToastKind::Success,
                        format!(
                            "{}: {} ({} B)",
                            t!("common.confirm"),
                            report.removed_blobs,
                            report.freed_bytes
                        ),
                    );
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

//! 原版清单拉取与并发下载安装异步编排（接入 60 ms 节流合流通道）。

use std::sync::Arc;

use gpui_kit::{App, AsyncApp};
use rust_i18n::t;
use silex_core::CoreError;
use silex_core::minecraft::{InstallEvent, InstallOptions, VanillaInstaller};
use silex_core::net::{
    DefaultMirrorProvider, DownloaderConfig, HttpClientOptions, MirrorProvider, build_http_client,
};
use uuid::Uuid;

use crate::runtime::TokioRuntime;
use crate::state::downloads::{DownloadCategory, DownloadTaskStatus};
use crate::state::throttle::{
    DEFAULT_MAX_BATCH_SIZE, DEFAULT_THROTTLE_INTERVAL, throttled_channel,
};
use crate::state::{AppState, ToastKind};

/// 格式化下载速率（字节/秒）为人类可读文本。
pub(crate) fn format_speed(bytes_per_sec: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = 1024.0 * 1024.0;
    let bps = bytes_per_sec as f64;
    if bps >= MB {
        format!("{:.1} MB/s", bps / MB)
    } else if bps >= KB {
        format!("{:.0} KB/s", bps / KB)
    } else {
        format!("{bytes_per_sec} B/s")
    }
}

/// 异步拉取 Minecraft 官方版本总清单（经由 `MirrorProvider` 与本地缓存回退）。
pub(crate) fn fetch_manifest(cx: &mut App) {
    let (downloads, config, paths) = {
        let app = cx.global::<AppState>();
        (app.downloads.clone(), app.config.clone(), app.paths.clone())
    };
    if downloads.read(cx).manifest_loading {
        return;
    }

    downloads.update(cx, |s, cx| {
        s.manifest_loading = true;
        s.last_error = None;
        cx.notify();
    });

    let Some(task) = TokioRuntime::spawn(cx, async move {
        let client = build_http_client(&HttpClientOptions::from_proxy(config.proxy.clone()))?;
        let mirror: Arc<dyn MirrorProvider> = Arc::new(DefaultMirrorProvider::new(config.mirror));
        let dl_cfg = DownloaderConfig {
            max_concurrency: config.max_concurrent_downloads,
            ..DownloaderConfig::default()
        };
        let installer = VanillaInstaller::new(client, mirror, dl_cfg)?;
        let mut opts = InstallOptions::new(config.minecraft_dir);
        if let Some(p) = paths {
            opts = opts.with_manifest_cache_path(p.cache_dir.join("version_manifest_v2.json"));
        }
        installer.fetch_manifest(&opts).await
    }) else {
        return;
    };

    cx.spawn(async move |cx: &mut AsyncApp| {
        let outcome = task.await;
        cx.update(|cx| {
            downloads.update(cx, |s, cx| {
                s.manifest_loading = false;
                match outcome {
                    Ok(Ok(manifest)) => s.manifest = Some(manifest),
                    Ok(Err(err)) => s.last_error = Some(err.to_string()),
                    Err(err) => s.last_error = Some(err.to_string()),
                }
                cx.notify();
            });
        });
    })
    .detach();
}

/// 启动一个原版 Minecraft 并发下载安装任务，通过 60 ms 节流通道批量刷新进度条。
pub(crate) fn start_vanilla_install(cx: &mut App, version_id: String) {
    let (downloads, versions, config, paths) = {
        let app = cx.global::<AppState>();
        (
            app.downloads.clone(),
            app.versions.clone(),
            app.config.clone(),
            app.paths.clone(),
        )
    };

    let task_id = format!("dl-{}", Uuid::new_v4().simple());
    let cancel_token = downloads.update(cx, |s, cx| {
        s.selected_version_id = None;
        s.category = DownloadCategory::Tasks;
        s.register_task(task_id.clone(), version_id.clone(), cx)
    });

    AppState::push_toast(
        cx,
        ToastKind::Info,
        format!("{}: {version_id}", t!("downloads.install_started")),
    );

    let (tx, mut rx) = throttled_channel::<InstallEvent>(512);
    let progress_cb = Arc::new(move |event: InstallEvent| {
        let _ = tx.try_send(event);
    });

    let mc_dir = config.minecraft_dir.clone();
    let isolation = silex_core::config::IsolationPolicy::Isolated;
    let ver_for_bg = version_id.clone();
    let cancel_for_bg = cancel_token.clone();

    let Some(install_task) = TokioRuntime::spawn(cx, async move {
        let client = build_http_client(&HttpClientOptions::from_proxy(config.proxy.clone()))?;
        let mirror: Arc<dyn MirrorProvider> = Arc::new(DefaultMirrorProvider::new(config.mirror));
        let dl_cfg = DownloaderConfig {
            max_concurrency: config.max_concurrent_downloads,
            ..DownloaderConfig::default()
        };
        let installer = VanillaInstaller::new(client, mirror, dl_cfg)?;
        let mut opts = InstallOptions::new(mc_dir);
        if let Some(p) = paths {
            opts = opts.with_manifest_cache_path(p.cache_dir.join("version_manifest_v2.json"));
        }
        installer
            .install_version(&ver_for_bg, &opts, cancel_for_bg, Some(progress_cb))
            .await
    }) else {
        downloads.update(cx, |s, cx| {
            s.fail_task(&task_id, t!("errors.runtime_unavailable").as_ref(), cx);
        });
        return;
    };

    // 60 ms 节流事件泵：将高频下载进度合流后批量通知 UI。
    let dl_for_pump = downloads.clone();
    let id_for_pump = task_id.clone();
    cx.spawn(async move |cx: &mut AsyncApp| {
        while let Some(batch) = rx
            .recv_batch(DEFAULT_THROTTLE_INTERVAL, DEFAULT_MAX_BATCH_SIZE)
            .await
        {
            cx.update(|cx| {
                dl_for_pump.update(cx, |s, cx| {
                    s.apply_install_events(&id_for_pump, &batch, cx);
                });
            });
        }
    })
    .detach();

    // 监听安装任务终态并刷新本地实例列表。
    let mc_dir_refresh = config.minecraft_dir;
    cx.spawn(async move |cx: &mut AsyncApp| {
        let outcome = install_task.await;
        cx.update(|cx| match outcome {
            Ok(Ok(_report)) => {
                versions.update(cx, |s, cx| {
                    s.refresh_instances(mc_dir_refresh, isolation, cx);
                });
                AppState::push_toast(
                    cx,
                    ToastKind::Success,
                    format!("{}: {version_id}", t!("downloads.install_finished")),
                );
            }
            Ok(Err(CoreError::Cancelled)) => {
                downloads.update(cx, |s, cx| s.cancel_task(&task_id, cx));
            }
            Ok(Err(err)) => {
                let already_cancelled = downloads
                    .read(cx)
                    .tasks
                    .iter()
                    .find(|t| t.id == task_id)
                    .is_some_and(|t| t.status == DownloadTaskStatus::Cancelled);
                if !already_cancelled {
                    downloads.update(cx, |s, cx| s.fail_task(&task_id, err.to_string(), cx));
                    AppState::push_toast(cx, ToastKind::Error, err.to_string());
                }
            }
            Err(err) => {
                downloads.update(cx, |s, cx| s.fail_task(&task_id, err.to_string(), cx));
            }
        });
    })
    .detach();
}

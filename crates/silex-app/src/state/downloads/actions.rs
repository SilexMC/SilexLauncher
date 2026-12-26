//! Minecraft 原版清单拉取与并发下载安装异步编排（接入 60 ms 节流合流通道）。

use std::sync::Arc;

use gpui_kit::{App, AsyncApp};
use silex_core::minecraft::{InstallOptions, VanillaInstaller};
use silex_core::net::{
    DefaultMirrorProvider, DownloaderConfig, HttpClientOptions, MirrorProvider, build_http_client,
};

use crate::runtime::TokioRuntime;
use crate::state::AppState;
use crate::state::downloads::loader::LoaderInstallSelection;
use crate::state::downloads::loader::actions as loader_actions;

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

/// 启动纯原版 Minecraft 下载安装（统一委托联合安装管线）。
#[allow(dead_code)]
pub(crate) fn start_vanilla_install(cx: &mut App, version_id: String) {
    let instance_name = version_id.clone();
    loader_actions::start_combined_install(
        cx,
        version_id,
        instance_name,
        LoaderInstallSelection::default(),
    );
}

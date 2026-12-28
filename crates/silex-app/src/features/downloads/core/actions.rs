//! Minecraft 原版清单拉取（SWR 缓存）与并发下载安装异步编排（接入 60 ms 节流合流通道）。

use std::time::Duration;

use gpui_kit::{App, AsyncApp};
use silex_content::cache::CacheLookup;
use silex_core::minecraft::{InstallOptions, VanillaInstaller, VersionManifest};
use silex_core::net::DownloaderConfig;

use crate::features::downloads::loader::LoaderInstallSelection;
use crate::features::downloads::loader::actions as loader_actions;
use crate::infra::runtime::TokioRuntime;
use crate::state::AppState;

const MANIFEST_CACHE_KEY: &str = "mc:manifest_v2";
const MANIFEST_CACHE_CATEGORY: &str = "mc:manifest";
const MANIFEST_SOFT_TTL: Duration = Duration::from_secs(30 * 60);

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

/// 异步拉取 Minecraft 官方版本总清单（启用 SWR 本地缓存，命中 `Fresh` 时直接返回）。
pub(crate) fn fetch_manifest(cx: &mut App) {
    fetch_manifest_with_options(cx, false);
}

/// 强制从网络刷新 Minecraft 官方版本总清单（刷新期间保留现有列表可见，成功后更新缓存）。
pub(crate) fn refresh_manifest(cx: &mut App) {
    fetch_manifest_with_options(cx, true);
}

fn fetch_manifest_with_options(cx: &mut App, force: bool) {
    let (downloads, config, paths, http_client, mirror, remote_cache) = {
        let app = cx.global::<AppState>();
        (
            crate::features::downloads::DownloadStoreGlobal::entity(cx),
            app.config.clone(),
            app.paths.clone(),
            app.http_client(),
            app.mirror_provider(),
            app.remote_cache(),
        )
    };
    if downloads.read(cx).manifest_loading {
        return;
    }

    let mut silent_revalidate = false;
    if !force
        && let Some(cache) = &remote_cache
        && let Ok(lookup) = cache.get_metadata(MANIFEST_CACHE_KEY, MANIFEST_SOFT_TTL)
    {
        match lookup {
            CacheLookup::Fresh(entry) => {
                if let Ok(manifest) = serde_json::from_str::<VersionManifest>(&entry.payload) {
                    downloads.update(cx, |s, cx| {
                        s.set_manifest(manifest);
                        s.manifest_loading = false;
                        s.last_error = None;
                        cx.notify();
                    });
                    return;
                }
            }
            CacheLookup::Stale(entry) => {
                if let Ok(manifest) = serde_json::from_str::<VersionManifest>(&entry.payload) {
                    downloads.update(cx, |s, cx| {
                        s.set_manifest(manifest);
                        s.manifest_loading = false;
                        s.last_error = None;
                        cx.notify();
                    });
                    silent_revalidate = true;
                }
            }
            CacheLookup::Miss => {}
        }
    }

    if !silent_revalidate {
        downloads.update(cx, |s, cx| {
            s.manifest_loading = true;
            s.last_error = None;
            cx.notify();
        });
    }

    let Some(task) = TokioRuntime::spawn(cx, async move {
        let dl_cfg = DownloaderConfig {
            max_concurrency: config.max_concurrent_downloads,
            ..DownloaderConfig::default()
        };
        let installer = VanillaInstaller::new(http_client, mirror, dl_cfg)?;
        let mut opts = InstallOptions::new(config.minecraft_dir);
        if let Some(p) = paths {
            opts = opts.with_manifest_cache_path(p.cache_dir.join("version_manifest_v2.json"));
        }
        let manifest = installer.fetch_manifest(&opts).await?;

        if let Some(cache) = remote_cache
            && let Ok(payload) = serde_json::to_string(&manifest)
            && let Err(err) = cache.put_metadata(
                MANIFEST_CACHE_KEY,
                MANIFEST_CACHE_CATEGORY,
                &payload,
                None,
                None,
            )
        {
            tracing::warn!(%err, "failed to write mc manifest to remote_cache");
        }

        Ok::<_, silex_core::CoreError>(manifest)
    }) else {
        return;
    };

    cx.spawn(async move |cx: &mut AsyncApp| {
        let outcome = task.await;
        cx.update(|cx| {
            downloads.update(cx, |s, cx| {
                if !silent_revalidate {
                    s.manifest_loading = false;
                }
                match outcome {
                    Ok(Ok(manifest)) => {
                        s.set_manifest(manifest);
                        s.last_error = None;
                    }
                    Ok(Err(err)) => {
                        if silent_revalidate {
                            tracing::warn!(%err, "silent mc manifest revalidation failed, keeping stale list");
                        } else {
                            s.last_error = Some(err.to_string());
                        }
                    }
                    Err(err) => {
                        if silent_revalidate {
                            tracing::warn!(%err, "silent mc manifest revalidation task failed, keeping stale list");
                        } else {
                            s.last_error = Some(err.to_string());
                        }
                    }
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

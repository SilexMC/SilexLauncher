//! 四大 Mod Loader 版本列表拉取（SWR 缓存）与联合安装（原版 -> Loader -> Processor -> OptiFine）状态动作。

use std::time::Duration;

use gpui_kit::{App, AsyncApp};
use rust_i18n::t;
use silex_content::cache::CacheLookup;
use silex_core::CoreError;
use silex_core::instance::LoaderKind;
use silex_core::loader::{LoaderService, LoaderVersionSummary};
use silex_core::net::DownloaderConfig;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use crate::app::{AppState, ToastKind};
use crate::features::downloads::loader::exec::{CombinedInstallRequest, execute_combined_install};
use crate::features::downloads::loader::{
    InstallTaskEvent, LoaderInstallSelection, LoaderListSlot, loader_display_name,
};
use crate::features::downloads::{DownloadCategory, DownloadTaskStatus};
use crate::features::session::localize_core_error;
use crate::infra::runtime::TokioRuntime;
use crate::infra::runtime::throttle::{
    DEFAULT_MAX_BATCH_SIZE, DEFAULT_THROTTLE_INTERVAL, throttled_channel,
};

const LOADER_CACHE_CATEGORY: &str = "loader:list";
const LOADER_SOFT_TTL: Duration = Duration::from_secs(30 * 60);

const fn loader_cache_id(kind: LoaderKind) -> &'static str {
    match kind {
        LoaderKind::Vanilla => "vanilla",
        LoaderKind::Forge => "forge",
        LoaderKind::NeoForge => "neoforge",
        LoaderKind::Fabric => "fabric",
        LoaderKind::OptiFine => "optifine",
    }
}

/// 异步拉取指定 `(mc_version, loader_kind)` 的可安装 Loader 版本列表（启用 SWR 本地缓存）。
pub(crate) fn fetch_loader_versions(cx: &mut App, mc_version: String, kind: LoaderKind) {
    let (downloads, max_concurrency, http_client, mirror, remote_cache) = {
        let app = cx.global::<AppState>();
        (
            crate::features::downloads::DownloadStoreGlobal::entity(cx),
            app.config.max_concurrent_downloads.max(1),
            app.http_client(),
            app.mirror_provider(),
            app.remote_cache(),
        )
    };
    let slot_key = (mc_version.clone(), loader_display_name(kind));
    let already_loading = matches!(
        downloads.read(cx).loader_lists.get(&slot_key),
        Some(LoaderListSlot::Loading)
    );
    if already_loading {
        return;
    }

    let remote_key = format!("loader:{}:{mc_version}", loader_cache_id(kind));
    let mut initial_slot = LoaderListSlot::Loading;
    let mut silent_revalidate = false;

    if let Some(cache) = &remote_cache
        && let Ok(lookup) = cache.get_metadata(&remote_key, LOADER_SOFT_TTL)
    {
        match lookup {
            CacheLookup::Fresh(entry) => {
                if let Ok(list) = serde_json::from_str::<Vec<LoaderVersionSummary>>(&entry.payload)
                {
                    downloads.update(cx, |s, cx| {
                        s.loader_lists
                            .insert(slot_key, LoaderListSlot::Loaded(list.into()));
                        cx.notify();
                    });
                    return;
                }
            }
            CacheLookup::Stale(entry) => {
                if let Ok(list) = serde_json::from_str::<Vec<LoaderVersionSummary>>(&entry.payload)
                {
                    initial_slot = LoaderListSlot::Loaded(list.into());
                    silent_revalidate = true;
                }
            }
            CacheLookup::Miss => {}
        }
    }

    downloads.update(cx, |s, cx| {
        s.loader_lists.insert(slot_key.clone(), initial_slot);
        cx.notify();
    });

    let Some(task) = TokioRuntime::spawn(cx, async move {
        let dl_cfg = DownloaderConfig {
            max_concurrency,
            ..DownloaderConfig::default()
        };
        let service = LoaderService::new(http_client, mirror, dl_cfg)?;
        let list = service
            .list_versions(kind, &mc_version, CancellationToken::new())
            .await?;

        if let Some(cache) = remote_cache
            && let Ok(payload) = serde_json::to_string(&list)
            && let Err(err) =
                cache.put_metadata(&remote_key, LOADER_CACHE_CATEGORY, &payload, None, None)
        {
            tracing::warn!(%err, key = %remote_key, "failed to write loader list to remote_cache");
        }

        Ok::<_, CoreError>(list)
    }) else {
        return;
    };

    cx.spawn(async move |cx: &mut AsyncApp| {
        let outcome = task.await;
        cx.update(|cx| {
            downloads.update(cx, |s, cx| {
                match outcome {
                    Ok(Ok(list)) => {
                        s.loader_lists
                            .insert(slot_key, LoaderListSlot::Loaded(list.into()));
                    }
                    Ok(Err(err)) => {
                        if silent_revalidate
                            || matches!(s.loader_lists.get(&slot_key), Some(LoaderListSlot::Loaded(_)))
                        {
                            tracing::warn!(%err, "silent loader list revalidation failed, keeping cached list");
                        } else {
                            s.loader_lists
                                .insert(slot_key, LoaderListSlot::Error(err.to_string().into()));
                        }
                    }
                    Err(err) => {
                        if silent_revalidate
                            || matches!(s.loader_lists.get(&slot_key), Some(LoaderListSlot::Loaded(_)))
                        {
                            tracing::warn!(%err, "silent loader list revalidation task failed, keeping cached list");
                        } else {
                            s.loader_lists
                                .insert(slot_key, LoaderListSlot::Error(err.to_string().into()));
                        }
                    }
                }
                cx.notify();
            });
        });
    })
    .detach();
}

struct SettleInstallParams<'a> {
    downloads: &'a gpui_kit::Entity<super::super::DownloadStoreState>,
    versions: &'a gpui_kit::Entity<crate::features::instances::core::InstanceStoreState>,
    layout: silex_core::config::StorageLayout,
    task_id: &'a str,
    final_name: &'a str,
}

/// 结算联合安装任务的最终结果，更新下载队列、刷新实例列表并弹出对应 Toast。
fn settle_combined_install(
    cx: &mut App,
    params: SettleInstallParams<'_>,
    outcome: Result<silex_core::Result<String>, tokio::task::JoinError>,
) {
    let SettleInstallParams {
        downloads,
        versions,
        layout,
        task_id,
        final_name,
    } = params;
    match outcome {
        Ok(Ok(instance_id)) => {
            downloads.update(cx, |s, cx| s.complete_task(task_id, cx));
            let select_id = cx
                .global::<AppState>()
                .config
                .auto_select_new_instance
                .then_some(instance_id);
            versions.update(cx, |s, cx| {
                s.refresh_instances_and_select(layout, select_id, cx);
            });
            AppState::push_toast(
                cx,
                ToastKind::Success,
                format!("{}: {final_name}", t!("downloads.install_finished")),
            );
        }
        Ok(Err(CoreError::Cancelled)) => {
            downloads.update(cx, |s, cx| s.cancel_task(task_id, cx));
        }
        Ok(Err(err)) => {
            let already_cancelled = downloads
                .read(cx)
                .tasks
                .iter()
                .find(|t| t.id == task_id)
                .is_some_and(|t| t.status == DownloadTaskStatus::Cancelled);
            if !already_cancelled {
                let msg = localize_core_error(&err);
                downloads.update(cx, |s, cx| s.fail_task(task_id, msg.clone(), cx));
                AppState::push_toast(cx, ToastKind::Error, msg);
            }
        }
        Err(err) => {
            downloads.update(cx, |s, cx| s.fail_task(task_id, err.to_string(), cx));
        }
    }
}

/// 启动原版 + 可选四大 Loader 的联合安装任务，通过 60 ms 节流通道更新队列与灵动状态岛。
pub(crate) fn start_combined_install(
    cx: &mut App,
    mc_version: String,
    instance_name: &str,
    selection: LoaderInstallSelection,
) {
    let (downloads, versions, config, paths) = {
        let app = cx.global::<AppState>();
        (
            crate::features::downloads::DownloadStoreGlobal::entity(cx),
            crate::features::instances::InstanceStoreGlobal::entity(cx),
            app.config.clone(),
            app.paths.clone(),
        )
    };
    let final_name = {
        let trimmed = instance_name.trim();
        if trimmed.is_empty() {
            match selection.summary_label() {
                Some(summary) => format!("{mc_version} ({summary})"),
                None => mc_version.clone(),
            }
        } else {
            trimmed.to_owned()
        }
    };

    let task_id = format!("dl-{}", Uuid::new_v4().simple());
    let cancel_token = downloads.update(cx, |s, cx| {
        s.selected_version_id = None;
        s.expanded_loader = None;
        s.category = DownloadCategory::Tasks;
        s.register_combined_task(
            task_id.clone(),
            mc_version.clone(),
            final_name.clone(),
            selection.clone(),
            cx,
        )
    });

    AppState::set_home_activity_index(cx, 0);
    AppState::push_toast(
        cx,
        ToastKind::Info,
        format!("{}: {final_name}", t!("downloads.install_started")),
    );

    let (tx, mut rx) = throttled_channel::<InstallTaskEvent>(512);
    let layout = config.storage_layout();
    let layout_for_refresh = layout.clone();
    let name_for_bg = final_name.clone();
    let cancel_for_bg = cancel_token;

    let Some(install_task) = TokioRuntime::spawn(cx, async move {
        execute_combined_install(
            CombinedInstallRequest {
                config,
                paths,
                layout,
                mc_version,
                instance_name: name_for_bg,
                selection,
            },
            cancel_for_bg,
            tx,
        )
        .await
    }) else {
        downloads.update(cx, |s, cx| {
            s.fail_task(&task_id, t!("errors.runtime_unavailable").as_ref(), cx);
        });
        return;
    };

    let dl_for_pump = downloads.clone();
    let id_for_pump = task_id.clone();
    cx.spawn(async move |cx: &mut AsyncApp| {
        let executor = cx.background_executor().clone();
        while let Some(batch) = rx
            .recv_batch(&executor, DEFAULT_THROTTLE_INTERVAL, DEFAULT_MAX_BATCH_SIZE)
            .await
        {
            cx.update(|cx| {
                dl_for_pump.update(cx, |s, cx| {
                    s.apply_task_events(&id_for_pump, &batch, cx);
                });
            });
        }
    })
    .detach();

    cx.spawn(async move |cx: &mut AsyncApp| {
        let outcome = install_task.await;
        cx.update(|cx| {
            settle_combined_install(
                cx,
                SettleInstallParams {
                    downloads: &downloads,
                    versions: &versions,
                    layout: layout_for_refresh,
                    task_id: &task_id,
                    final_name: &final_name,
                },
                outcome,
            );
        });
    })
    .detach();
}

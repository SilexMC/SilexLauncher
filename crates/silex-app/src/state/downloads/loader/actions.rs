//! 四大 Mod Loader 版本列表拉取与联合安装（原版 -> Loader -> Processor -> OptiFine）状态动作。

use std::sync::Arc;

use gpui_kit::{App, AsyncApp};
use rust_i18n::t;
use silex_core::CoreError;
use silex_core::instance::LoaderKind;
use silex_core::loader::LoaderService;
use silex_core::net::{
    DefaultMirrorProvider, DownloaderConfig, HttpClientOptions, MirrorProvider, build_http_client,
};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use crate::runtime::TokioRuntime;
use crate::runtime::throttle::{
    DEFAULT_MAX_BATCH_SIZE, DEFAULT_THROTTLE_INTERVAL, throttled_channel,
};
use crate::state::downloads::loader::exec::execute_combined_install;
use crate::state::downloads::loader::{
    InstallTaskEvent, LoaderInstallSelection, LoaderListSlot, loader_display_name,
};
use crate::state::downloads::{DownloadCategory, DownloadTaskStatus};
use crate::state::session::localize_core_error;
use crate::state::{AppState, ToastKind};

/// 异步拉取指定 `(mc_version, loader_kind)` 的可安装 Loader 版本列表。
pub(crate) fn fetch_loader_versions(cx: &mut App, mc_version: String, kind: LoaderKind) {
    let (downloads, config) = {
        let app = cx.global::<AppState>();
        (app.downloads.clone(), app.config.clone())
    };
    let cache_key = (mc_version.clone(), loader_display_name(kind));
    let already_loading = matches!(
        downloads.read(cx).loader_lists.get(&cache_key),
        Some(LoaderListSlot::Loading)
    );
    if already_loading {
        return;
    }

    downloads.update(cx, |s, cx| {
        s.loader_lists
            .insert(cache_key.clone(), LoaderListSlot::Loading);
        cx.notify();
    });

    let Some(task) = TokioRuntime::spawn(cx, async move {
        let client = build_http_client(&HttpClientOptions::from_app_config(&config))?;
        let mirror: Arc<dyn MirrorProvider> =
            Arc::new(DefaultMirrorProvider::new(config.mirror.clone()));
        let dl_cfg = DownloaderConfig {
            max_concurrency: config.max_concurrent_downloads.max(1),
            ..DownloaderConfig::default()
        };
        let service = LoaderService::new(client, mirror, dl_cfg)?;
        service
            .list_versions(kind, &mc_version, CancellationToken::new())
            .await
    }) else {
        return;
    };

    cx.spawn(async move |cx: &mut AsyncApp| {
        let outcome = task.await;
        cx.update(|cx| {
            downloads.update(cx, |s, cx| {
                let slot = match outcome {
                    Ok(Ok(list)) => LoaderListSlot::Loaded(list),
                    Ok(Err(err)) => LoaderListSlot::Error(err.to_string()),
                    Err(err) => LoaderListSlot::Error(err.to_string()),
                };
                s.loader_lists.insert(cache_key, slot);
                cx.notify();
            });
        });
    })
    .detach();
}

/// 结算联合安装任务的最终结果，更新下载队列、刷新实例列表并弹出对应 Toast。
fn settle_combined_install(
    cx: &mut App,
    downloads: &gpui_kit::Entity<super::super::DownloadStoreState>,
    versions: &gpui_kit::Entity<crate::state::instances::InstanceStoreState>,
    layout: silex_core::config::StorageLayout,
    task_id: &str,
    final_name: &str,
    outcome: Result<silex_core::Result<()>, tokio::task::JoinError>,
) {
    match outcome {
        Ok(Ok(())) => {
            downloads.update(cx, |s, cx| s.complete_task(task_id, cx));
            versions.update(cx, |s, cx| s.refresh_instances(layout, cx));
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
    instance_name: String,
    selection: LoaderInstallSelection,
) {
    let (downloads, versions, config, paths) = {
        let app = cx.global::<AppState>();
        (
            app.downloads.clone(),
            app.instances.clone(),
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

    AppState::push_toast(
        cx,
        ToastKind::Info,
        format!("{}: {final_name}", t!("downloads.install_started")),
    );

    let (tx, mut rx) = throttled_channel::<InstallTaskEvent>(512);
    let layout = config.storage_layout();
    let layout_for_refresh = layout.clone();
    let mc_for_bg = mc_version.clone();
    let name_for_bg = final_name.clone();
    let cancel_for_bg = cancel_token.clone();

    let Some(install_task) = TokioRuntime::spawn(cx, async move {
        execute_combined_install(
            config,
            paths,
            layout,
            mc_for_bg,
            name_for_bg,
            selection,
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
                &downloads,
                &versions,
                layout_for_refresh,
                &task_id,
                &final_name,
                outcome,
            );
        });
    })
    .detach();
}

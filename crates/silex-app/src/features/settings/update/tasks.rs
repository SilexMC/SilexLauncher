//! 设置页「更新」分区的 GitHub Releases 手动检查与下载应用后台任务。

use std::path::PathBuf;
use std::time::{Duration, Instant};

use gpui_kit::{App, Context, Task};
use rust_i18n::t;
use silex_core::updater::{
    UpdateCheckOptions, UpdateCheckResult, UpdateDownloadProgress, apply_downloaded_update,
    check_github_release, download_update_asset,
};
use tokio::sync::mpsc;
use tokio::task::JoinError;
use tokio_util::sync::CancellationToken;

use crate::app::{AppState, ToastKind};
use crate::features::settings::update::{UpdaterUiState, effective_include_prerelease};
use crate::features::settings::{SettingsPage, UpdaterSettingsState};
use crate::infra::runtime::TokioRuntime;

/// 手动检查更新的前置派发结果。
pub(super) enum CheckStartOutcome {
    /// 当前处于不可重入忙态，幂等跳过。
    SkippedBusy,
    /// `TokioRuntime` 不可用，已优雅转入 `UpdaterUiState::Error`。
    RuntimeUnavailable,
    /// 已切换至 `UpdaterUiState::Checking` 并成功派发后台检查任务。
    Started(Task<Result<silex_core::Result<UpdateCheckResult>, JoinError>>),
}

/// 校验状态机忙态并尝试派发 GitHub Releases 检查任务。
pub(super) fn begin_check_update(
    updater: &mut UpdaterSettingsState,
    cx: &App,
) -> CheckStartOutcome {
    if updater.state.is_busy() {
        return CheckStartOutcome::SkippedBusy;
    }

    let client = cx.global::<AppState>().http_client();
    let options = UpdateCheckOptions::for_current_version(
        env!("CARGO_PKG_VERSION"),
        effective_include_prerelease(cx),
    );

    let Some(task) =
        TokioRuntime::spawn(
            cx,
            async move { check_github_release(&client, &options).await },
        )
    else {
        updater.state = UpdaterUiState::Error {
            message: t!("settings.update_runtime_unavailable").to_string(),
            release: None,
        };
        return CheckStartOutcome::RuntimeUnavailable;
    };

    updater.state = UpdaterUiState::Checking;
    CheckStartOutcome::Started(task)
}

/// 将检查更新后台任务的执行结果映射至状态机。
pub(super) fn apply_check_outcome(
    state: &mut UpdaterUiState,
    outcome: Result<silex_core::Result<UpdateCheckResult>, JoinError>,
) {
    match outcome {
        Ok(Ok(UpdateCheckResult::UpdateAvailable(release))) => {
            *state = UpdaterUiState::Available { release };
        }
        Ok(Ok(UpdateCheckResult::UpToDate { latest_tag })) => {
            *state = UpdaterUiState::UpToDate { latest_tag };
        }
        Ok(Ok(UpdateCheckResult::NoReleases)) => {
            *state = UpdaterUiState::NoReleases;
        }
        Ok(Err(err)) => {
            tracing::warn!(%err, "failed to check GitHub releases");
            *state = UpdaterUiState::Error {
                message: err.to_string(),
                release: None,
            };
        }
        Err(err) => {
            tracing::warn!(%err, "update check task join error");
            *state = UpdaterUiState::Error {
                message: err.to_string(),
                release: None,
            };
        }
    }
}

/// 取消正在进行的更新包下载，返回状态机是否发生回退变更。
pub(super) fn cancel_download(updater: &mut UpdaterSettingsState) -> bool {
    if let Some(token) = updater.cancel_token.take() {
        token.cancel();
    }
    if matches!(updater.state, UpdaterUiState::Downloading { .. }) {
        let prev = std::mem::replace(&mut updater.state, UpdaterUiState::Idle);
        if let UpdaterUiState::Downloading { release, .. } = prev {
            updater.state = UpdaterUiState::Available { release };
            return true;
        }
    }
    false
}

/// 仅由用户主动点击触发：从 GitHub Releases 检查是否存在高于当前版本的新发布。
pub(super) fn trigger_check_update(page: &mut SettingsPage, cx: &mut Context<SettingsPage>) {
    let task = match begin_check_update(&mut page.updater, cx) {
        CheckStartOutcome::SkippedBusy => return,
        CheckStartOutcome::RuntimeUnavailable => {
            cx.notify();
            return;
        }
        CheckStartOutcome::Started(task) => {
            cx.notify();
            task
        }
    };

    cx.spawn(async move |this, cx| {
        let outcome = task.await;
        if let Err(err) = this.update(cx, |s, cx| {
            apply_check_outcome(&mut s.updater.state, outcome);
            cx.notify();
        }) {
            tracing::debug!(%err, "settings page dropped before update check completed");
        }
    })
    .detach();
}

/// 取消正在进行的更新包下载。
pub(super) fn cancel_update_download(page: &mut SettingsPage, cx: &mut Context<SettingsPage>) {
    if cancel_download(&mut page.updater) {
        cx.notify();
    }
}

/// 由用户确认后触发：下载匹配到的 GitHub Release 资产，校验后原地替换并重启启动器。
pub(super) fn trigger_download_and_apply(page: &mut SettingsPage, cx: &mut Context<SettingsPage>) {
    let cancel = CancellationToken::new();
    let cancel_for_task = cancel.clone();

    let prev = std::mem::replace(&mut page.updater.state, UpdaterUiState::Idle);
    let release = match prev {
        UpdaterUiState::Available { release } => release,
        other => {
            page.updater.state = other;
            return;
        }
    };
    let Some(asset) = release.asset.clone() else {
        let url = release.html_url.clone();
        page.updater.state = UpdaterUiState::Available { release };
        cx.open_url(&url);
        return;
    };
    if let Some(old_token) = page.updater.cancel_token.replace(cancel) {
        old_token.cancel();
    }
    let total = (asset.size > 0).then_some(asset.size);
    page.updater.state = UpdaterUiState::Downloading {
        release,
        downloaded: 0,
        total,
    };
    cx.notify();

    let client = cx.global::<AppState>().http_client();
    let cache_dir = cx
        .global::<AppState>()
        .paths
        .as_ref()
        .map(|p| p.cache_dir.join("updates"))
        .unwrap_or_else(|| std::env::temp_dir().join("SilexLauncher-updates"));
    let dest_path: PathBuf = cache_dir.join(&asset.name);

    let (progress_tx, mut progress_rx) = mpsc::unbounded_channel::<UpdateDownloadProgress>();

    // 启动进度接收循环，将后台流式下载字节数同步到 GPUI 视图状态
    cx.spawn(async move |this, cx| {
        while let Some(prog) = progress_rx.recv().await {
            if this
                .update(cx, |s, cx| {
                    if let UpdaterUiState::Downloading {
                        downloaded, total, ..
                    } = &mut s.updater.state
                    {
                        *downloaded = prog.downloaded_bytes;
                        *total = prog.total_bytes;
                        cx.notify();
                    }
                })
                .is_err()
            {
                break;
            }
        }
    })
    .detach();

    let Some(dl_task) = TokioRuntime::spawn(cx, async move {
        let mut last_emit = Instant::now()
            .checked_sub(Duration::from_secs(1))
            .unwrap_or_else(Instant::now);
        download_update_asset(&client, &asset, &dest_path, &cancel_for_task, |prog| {
            let now = Instant::now();
            let done = prog
                .total_bytes
                .is_some_and(|total| prog.downloaded_bytes >= total);
            if done || now.duration_since(last_emit) >= Duration::from_millis(60) {
                last_emit = now;
                if let Err(err) = progress_tx.send(prog) {
                    tracing::debug!(error = %err, "自更新下载进度通道已关闭");
                }
            }
        })
        .await
    }) else {
        page.updater.cancel_token = None;
        page.updater
            .state
            .transition_to_error(t!("settings.update_runtime_unavailable").to_string());
        cx.notify();
        return;
    };

    cx.spawn(async move |this, cx| {
        let dl_outcome = dl_task.await;
        let downloaded_path = match dl_outcome {
            Ok(Ok(path)) => path,
            Ok(Err(silex_core::CoreError::Cancelled)) => {
                if let Err(err) = this.update(cx, |s, cx| {
                    s.updater.cancel_token = None;
                    let prev = std::mem::replace(&mut s.updater.state, UpdaterUiState::Idle);
                    if let UpdaterUiState::Downloading { release, .. }
                    | UpdaterUiState::Available { release } = prev
                    {
                        s.updater.state = UpdaterUiState::Available { release };
                    }
                    cx.notify();
                }) {
                    tracing::debug!(
                        %err,
                        "settings page dropped before download cancellation update"
                    );
                }
                cx.update(|cx| {
                    AppState::push_toast(
                        cx,
                        ToastKind::Info,
                        t!("settings.update_download_cancelled").to_string(),
                    );
                });
                return;
            }
            Ok(Err(err)) => {
                tracing::warn!(%err, "failed to download launcher update");
                if let Err(update_err) = this.update(cx, |s, cx| {
                    s.updater.cancel_token = None;
                    s.updater.state.transition_to_error(err.to_string());
                    cx.notify();
                }) {
                    tracing::debug!(%update_err, "settings page dropped before download error update");
                }
                return;
            }
            Err(err) => {
                tracing::warn!(%err, "update download task join error");
                if let Err(update_err) = this.update(cx, |s, cx| {
                    s.updater.cancel_token = None;
                    s.updater.state.transition_to_error(err.to_string());
                    cx.notify();
                }) {
                    tracing::debug!(
                        %update_err,
                        "settings page dropped before download join error update"
                    );
                }
                return;
            }
        };

        // 进入校验与原地替换阶段
        if let Err(err) = this.update(cx, |s, cx| {
            s.updater.cancel_token = None;
            let prev = std::mem::replace(&mut s.updater.state, UpdaterUiState::Idle);
            if let UpdaterUiState::Downloading { release, .. } = prev {
                s.updater.state = UpdaterUiState::Applying { release };
            }
            cx.notify();
        }) {
            tracing::debug!(%err, "settings page dropped before applying update");
        }

        let apply_handle = cx.update(|cx| {
            TokioRuntime::spawn(cx, async move {
                tokio::task::spawn_blocking(move || apply_downloaded_update(&downloaded_path)).await
            })
        });

        let Some(apply_task) = apply_handle else {
            if let Err(err) = this.update(cx, |s, cx| {
                s.updater
                    .state
                    .transition_to_error(t!("settings.update_runtime_unavailable").to_string());
                cx.notify();
            }) {
                tracing::debug!(%err, "settings page dropped before apply runtime error update");
            }
            return;
        };

        let apply_outcome = apply_task.await;
        match apply_outcome {
            Ok(Ok(Ok(()))) => {
                tracing::info!("launcher update applied, restarting into new binary");
                cx.update(|cx| cx.quit());
            }
            Ok(Ok(Err(err))) => {
                tracing::error!(%err, "failed to apply downloaded launcher update");
                if let Err(update_err) = this.update(cx, |s, cx| {
                    s.updater.state.transition_to_error(err.to_string());
                    cx.notify();
                }) {
                    tracing::debug!(%update_err, "settings page dropped before apply error update");
                }
            }
            Ok(Err(err)) | Err(err) => {
                tracing::error!(%err, "apply update task join error");
                if let Err(update_err) = this.update(cx, |s, cx| {
                    s.updater.state.transition_to_error(err.to_string());
                    cx.notify();
                }) {
                    tracing::debug!(
                        %update_err,
                        "settings page dropped before apply join error update"
                    );
                }
            }
        }
    })
    .detach();
}

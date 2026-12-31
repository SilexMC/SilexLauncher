//! 设置页「更新」分区的 GitHub Releases 手动检查与下载应用后台任务。

use std::path::PathBuf;
use std::time::{Duration, Instant};

use gpui_kit::{App, AsyncApp, Entity};
use rust_i18n::t;
use silex_core::updater::{
    UpdateCheckOptions, UpdateCheckResult, UpdateDownloadProgress, apply_downloaded_update,
    check_github_release, download_update_asset,
};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

use crate::app::{AppState, ToastKind};
use crate::features::settings::SettingsPage;
use crate::features::settings::update::UpdaterUiState;
use crate::infra::runtime::TokioRuntime;

/// 仅由用户主动点击触发：从 GitHub Releases 检查是否存在高于当前版本的新发布。
pub(super) fn trigger_check_update(page: Entity<SettingsPage>, cx: &mut App) {
    let include_prerelease = {
        let state = page.read(cx);
        if matches!(
            state.updater.state,
            UpdaterUiState::Checking
                | UpdaterUiState::Downloading { .. }
                | UpdaterUiState::Applying { .. }
        ) {
            return;
        }
        state.updater.include_prerelease
    };

    let client = cx.global::<AppState>().http_client();
    let options =
        UpdateCheckOptions::for_current_version(env!("CARGO_PKG_VERSION"), include_prerelease);

    page.update(cx, |s, cx| {
        s.updater.state = UpdaterUiState::Checking;
        cx.notify();
    });

    let Some(task) =
        TokioRuntime::spawn(
            cx,
            async move { check_github_release(&client, &options).await },
        )
    else {
        page.update(cx, |s, cx| {
            s.updater.state = UpdaterUiState::Error {
                message: t!("settings.update_runtime_unavailable").to_string(),
                release: None,
            };
            cx.notify();
        });
        return;
    };

    cx.spawn(async move |cx: &mut AsyncApp| {
        let outcome = task.await;
        cx.update(|cx| {
            page.update(cx, |s, cx| {
                match outcome {
                    Ok(Ok(UpdateCheckResult::UpdateAvailable(release))) => {
                        s.updater.state = UpdaterUiState::Available { release };
                    }
                    Ok(Ok(UpdateCheckResult::UpToDate { latest_tag })) => {
                        s.updater.state = UpdaterUiState::UpToDate { latest_tag };
                    }
                    Ok(Ok(UpdateCheckResult::NoReleases)) => {
                        s.updater.state = UpdaterUiState::NoReleases;
                    }
                    Ok(Err(err)) => {
                        tracing::warn!(%err, "failed to check GitHub releases");
                        s.updater.state = UpdaterUiState::Error {
                            message: err.to_string(),
                            release: None,
                        };
                    }
                    Err(err) => {
                        tracing::warn!(%err, "update check task join error");
                        s.updater.state = UpdaterUiState::Error {
                            message: err.to_string(),
                            release: None,
                        };
                    }
                }
                cx.notify();
            });
        });
    })
    .detach();
}

/// 取消正在进行的更新包下载。
pub(super) fn cancel_update_download(page: &Entity<SettingsPage>, cx: &mut App) {
    page.update(cx, |s, cx| {
        if let Some(token) = s.updater.cancel_token.take() {
            token.cancel();
        }
        if matches!(s.updater.state, UpdaterUiState::Downloading { .. }) {
            let prev = std::mem::replace(&mut s.updater.state, UpdaterUiState::Idle);
            if let UpdaterUiState::Downloading { release, .. } = prev {
                s.updater.state = UpdaterUiState::Available { release };
                cx.notify();
            }
        }
    });
}

/// 将当前状态机中持有的 `ReleaseInfo` 原地移出至 `Error` 状态，避免整块克隆。
fn transition_to_error(state: &mut UpdaterUiState, message: String) {
    let prev = std::mem::replace(state, UpdaterUiState::Idle);
    let release = match prev {
        UpdaterUiState::Available { release }
        | UpdaterUiState::Downloading { release, .. }
        | UpdaterUiState::Applying { release } => Some(release),
        UpdaterUiState::Error { release, .. } => release,
        _ => None,
    };
    *state = UpdaterUiState::Error { message, release };
}

/// 由用户确认后触发：下载匹配到的 GitHub Release 资产，校验后原地替换并重启启动器。
pub(super) fn trigger_download_and_apply(page: Entity<SettingsPage>, cx: &mut App) {
    let cancel = CancellationToken::new();
    let cancel_for_task = cancel.clone();

    enum StartDownload {
        Ready(silex_core::updater::ReleaseAsset),
        OpenUrl(String),
        Skip,
    }

    let start = page.update(cx, |s, cx| {
        let prev = std::mem::replace(&mut s.updater.state, UpdaterUiState::Idle);
        let release = match prev {
            UpdaterUiState::Available { release } => release,
            other => {
                s.updater.state = other;
                return StartDownload::Skip;
            }
        };
        let Some(asset) = release.asset.clone() else {
            let url = release.html_url.clone();
            s.updater.state = UpdaterUiState::Available { release };
            return StartDownload::OpenUrl(url);
        };
        if let Some(old_token) = s.updater.cancel_token.replace(cancel) {
            old_token.cancel();
        }
        let total = (asset.size > 0).then_some(asset.size);
        s.updater.state = UpdaterUiState::Downloading {
            release,
            downloaded: 0,
            total,
        };
        cx.notify();
        StartDownload::Ready(asset)
    });

    let asset = match start {
        StartDownload::Ready(asset) => asset,
        StartDownload::OpenUrl(url) => {
            cx.open_url(&url);
            return;
        }
        StartDownload::Skip => return,
    };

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
    let page_for_progress = page.clone();
    cx.spawn(async move |cx: &mut AsyncApp| {
        while let Some(prog) = progress_rx.recv().await {
            cx.update(|cx| {
                page_for_progress.update(cx, |s, cx| {
                    if let UpdaterUiState::Downloading {
                        downloaded, total, ..
                    } = &mut s.updater.state
                    {
                        *downloaded = prog.downloaded_bytes;
                        *total = prog.total_bytes;
                        cx.notify();
                    }
                });
            });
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
        page.update(cx, |s, cx| {
            s.updater.cancel_token = None;
            transition_to_error(
                &mut s.updater.state,
                t!("settings.update_runtime_unavailable").to_string(),
            );
            cx.notify();
        });
        return;
    };

    cx.spawn(async move |cx: &mut AsyncApp| {
        let dl_outcome = dl_task.await;
        let downloaded_path = match dl_outcome {
            Ok(Ok(path)) => path,
            Ok(Err(silex_core::CoreError::Cancelled)) => {
                cx.update(|cx| {
                    page.update(cx, |s, cx| {
                        s.updater.cancel_token = None;
                        let prev = std::mem::replace(&mut s.updater.state, UpdaterUiState::Idle);
                        if let UpdaterUiState::Downloading { release, .. }
                        | UpdaterUiState::Available { release } = prev
                        {
                            s.updater.state = UpdaterUiState::Available { release };
                        }
                        cx.notify();
                    });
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
                cx.update(|cx| {
                    page.update(cx, |s, cx| {
                        s.updater.cancel_token = None;
                        transition_to_error(&mut s.updater.state, err.to_string());
                        cx.notify();
                    });
                });
                return;
            }
            Err(err) => {
                tracing::warn!(%err, "update download task join error");
                cx.update(|cx| {
                    page.update(cx, |s, cx| {
                        s.updater.cancel_token = None;
                        transition_to_error(&mut s.updater.state, err.to_string());
                        cx.notify();
                    });
                });
                return;
            }
        };

        // 进入校验与原地替换阶段
        cx.update(|cx| {
            page.update(cx, |s, cx| {
                s.updater.cancel_token = None;
                let prev = std::mem::replace(&mut s.updater.state, UpdaterUiState::Idle);
                if let UpdaterUiState::Downloading { release, .. } = prev {
                    s.updater.state = UpdaterUiState::Applying { release };
                }
                cx.notify();
            });
        });

        let apply_handle = cx.update(|cx| {
            TokioRuntime::spawn(cx, async move {
                tokio::task::spawn_blocking(move || apply_downloaded_update(&downloaded_path)).await
            })
        });

        let Some(apply_task) = apply_handle else {
            cx.update(|cx| {
                page.update(cx, |s, cx| {
                    transition_to_error(
                        &mut s.updater.state,
                        t!("settings.update_runtime_unavailable").to_string(),
                    );
                    cx.notify();
                });
            });
            return;
        };

        let apply_outcome = apply_task.await;
        cx.update(|cx| match apply_outcome {
            Ok(Ok(Ok(()))) => {
                tracing::info!("launcher update applied, restarting into new binary");
                cx.quit();
            }
            Ok(Ok(Err(err))) => {
                tracing::error!(%err, "failed to apply downloaded launcher update");
                page.update(cx, |s, cx| {
                    transition_to_error(&mut s.updater.state, err.to_string());
                    cx.notify();
                });
            }
            Ok(Err(err)) | Err(err) => {
                tracing::error!(%err, "apply update task join error");
                page.update(cx, |s, cx| {
                    transition_to_error(&mut s.updater.state, err.to_string());
                    cx.notify();
                });
            }
        });
    })
    .detach();
}

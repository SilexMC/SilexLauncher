//! 一键启动全流程异步编排控制器（方案 A：继承链拍平 -> Java 匹配 -> Natives 解压 -> 进程托管）。
//!
//! 视图层严禁直接拼装核心启动逻辑，所有启动、取消与强杀操作均经本模块派发至 `TokioRuntime`。

use std::sync::Arc;

use gpui_kit::{App, AsyncApp, Entity, WeakEntity};
use rust_i18n::t;
use silex_core::CoreError;
use silex_core::auth::{AccountService, AccountSummary};
use silex_core::config::{AppConfig, GameLanguageSyncMode, LauncherPaths, LauncherVisibility};
use silex_core::instance::InstanceRecord;
use tokio::sync::Mutex;
use tokio_util::sync::CancellationToken;

use super::LogStoreGlobal;
use super::logs_store::LogStore;
use super::prepare::{LaunchSpawnRequest, prepare_and_spawn, prepare_auth};
use super::prepare_runtime::localize_core_error;
use crate::app::{AppState, ToastKind};
use crate::features::accounts::{AccountStoreGlobal, AddAccountTab};
use crate::features::instances::core::{InstanceStoreState, LaunchPhase};
use crate::infra::runtime::TokioRuntime;

/// 触发当前活跃实例的一键启动流程。
pub(crate) fn start_launch(cx: &mut App) {
    let active = crate::features::instances::InstanceStoreGlobal::entity(cx)
        .read(cx)
        .active_instance()
        .cloned();
    let Some(instance) = active else {
        AppState::push_toast(cx, ToastKind::Warning, t!("home.no_instance").to_string());
        return;
    };
    start_launch_inner(cx, instance, None);
}

/// 通过 1.20+ QuickPlay 参数快捷启动指定实例的单人世界存档。
pub(crate) fn start_launch_world(cx: &mut App, instance_id: String, world_folder: String) {
    let found = crate::features::instances::InstanceStoreGlobal::entity(cx)
        .read(cx)
        .instances
        .iter()
        .find(|i| i.manifest.id == instance_id)
        .cloned();
    let Some(instance) = found else {
        AppState::push_toast(cx, ToastKind::Warning, t!("home.no_instance").to_string());
        return;
    };
    start_launch_inner(cx, instance, Some(world_folder));
}

fn start_launch_inner(cx: &mut App, instance: InstanceRecord, quick_play_world: Option<String>) {
    let (versions, logs, accounts, config, paths, account_service) = {
        let app = cx.global::<AppState>();
        (
            crate::features::instances::InstanceStoreGlobal::entity(cx),
            LogStoreGlobal::entity(cx),
            AccountStoreGlobal::entity(cx),
            app.config.clone(),
            app.paths.clone(),
            app.account_service.clone(),
        )
    };

    if versions.read(cx).launch_phase != LaunchPhase::Idle {
        focus_log_window_or_toast(cx);
        return;
    }

    let Some(account) = accounts.read(cx).active_account().cloned() else {
        AppState::push_toast(cx, ToastKind::Warning, t!("home.need_account").to_string());
        accounts.update(cx, |state, cx| {
            state.open_add_modal(AddAccountTab::Offline, cx);
        });
        return;
    };

    let (Some(paths), Some(account_service)) = (paths, account_service) else {
        AppState::push_toast(
            cx,
            ToastKind::Error,
            t!("errors.network_failed").to_string(),
        );
        return;
    };

    let cancel = CancellationToken::new();
    let cancel_for_pipeline = cancel.clone();
    AppState::set_home_activity_index(cx, 0);

    let ctx = LaunchPipelineContext {
        logs,
        instance,
        account,
        config,
        paths,
        account_service,
        quick_play_world,
        cancel: cancel_for_pipeline,
    };

    versions.update(cx, |state, cx| {
        state.set_launch_phase(LaunchPhase::Auth, 0.15, cx);
        let task = cx.spawn(
            async move |weak: WeakEntity<InstanceStoreState>, cx: &mut AsyncApp| {
                run_launch_pipeline(weak, ctx, cx).await;
            },
        );
        state.bind_launch_task(cancel, task, cx);
    });
}

/// 取消正在准备中的启动流程，或强杀正在运行的游戏进程。
pub(crate) fn cancel_or_kill_launch(cx: &mut App) {
    let (versions, logs) = (
        crate::features::instances::InstanceStoreGlobal::entity(cx).clone(),
        LogStoreGlobal::entity(cx),
    );

    match versions.read(cx).launch_phase {
        LaunchPhase::Idle => {}
        LaunchPhase::Running => {
            logs.update(cx, |store, cx| store.kill_running_process(cx));
            versions.update(cx, |state, cx| {
                state.set_launch_phase(LaunchPhase::Idle, 0.0, cx);
            });
            AppState::push_toast(cx, ToastKind::Info, t!("home.kill").to_string());
        }
        LaunchPhase::Auth | LaunchPhase::Java | LaunchPhase::Natives => {
            versions.update(cx, |state, cx| state.cancel_launch_preparation(cx));
            AppState::push_toast(cx, ToastKind::Info, t!("common.cancel").to_string());
        }
    }
}

/// 打开或聚焦独立实时脱敏日志窗口。
pub(crate) fn focus_log_window_or_toast(cx: &mut App) {
    AppState::open_log_window(cx);
}

struct LaunchPipelineContext {
    logs: Entity<LogStore>,
    instance: InstanceRecord,
    account: AccountSummary,
    config: AppConfig,
    paths: LauncherPaths,
    account_service: Arc<Mutex<AccountService>>,
    quick_play_world: Option<String>,
    cancel: CancellationToken,
}

async fn run_launch_pipeline(
    weak_versions: WeakEntity<InstanceStoreState>,
    ctx: LaunchPipelineContext,
    cx: &mut AsyncApp,
) {
    let LaunchPipelineContext {
        logs,
        instance,
        account,
        config,
        paths,
        account_service,
        quick_play_world,
        cancel,
    } = ctx;

    let auth_cancel = cancel.clone();
    let auth_cfg = config.clone();
    let auth_task = cx.update(|cx| {
        TokioRuntime::spawn(cx, async move {
            prepare_auth(&paths, &auth_cfg, account_service, account, auth_cancel).await
        })
    });
    let Some(prepared_auth) = await_core_task(auth_task, &weak_versions, cx).await else {
        return;
    };
    let auth = prepared_auth.context;
    let offline_skin_server = prepared_auth.offline_skin_server;
    if cancel.is_cancelled() {
        reset_idle(&weak_versions, cx);
        return;
    }

    let _ = weak_versions.update(cx, |s, cx| s.set_launch_phase(LaunchPhase::Java, 0.5, cx));

    let layout = config.storage_layout();
    let layout_for_spawn = layout.clone();
    let launch_cfg = config.launch.clone();
    let java_cfg = config.java.clone();
    let visibility = launch_cfg.launcher_visibility;
    let game_language_sync = match config.game_language_sync {
        GameLanguageSyncMode::Off => None,
        mode => {
            let lang = cx.update(|cx| cx.global::<AppState>().locale.minecraft_lang_code());
            Some((lang, mode))
        }
    };
    let spawn_task = cx.update(|cx| {
        TokioRuntime::spawn(cx, async move {
            tokio::task::spawn_blocking(move || {
                prepare_and_spawn(
                    LaunchSpawnRequest {
                        layout: &layout_for_spawn,
                        record: &instance,
                        launch_cfg: &launch_cfg,
                        java_cfg: &java_cfg,
                        game_language_sync,
                        auth,
                        quick_play_world,
                    },
                    &cancel,
                )
            })
            .await
            .map_err(|err| CoreError::InvalidConfig {
                detail: err.to_string(),
            })?
        })
    });
    let _ = weak_versions.update(cx, |s, cx| {
        s.set_launch_phase(LaunchPhase::Natives, 0.82, cx);
    });
    let Some(spawned) = await_core_task(spawn_task, &weak_versions, cx).await else {
        return;
    };

    match visibility {
        LauncherVisibility::KeepOpen => {}
        LauncherVisibility::MinimizeToTray => {
            cx.update(AppState::hide_to_tray);
        }
        LauncherVisibility::CloseOnLaunch => {
            cx.update(|cx| cx.quit());
        }
    }

    let weak_on_exit = weak_versions.clone();
    logs.update(cx, |store, cx| {
        store.clear(cx);
        store.attach_process(
            spawned.handle,
            spawned.logs,
            move |exit_status, cx| {
                // 游戏进程结束后再释放本地离线皮肤服务，确保运行期间皮肤与材质请求持续可用。
                drop(offline_skin_server);
                let _ = weak_on_exit.update(cx, |state, cx| {
                    state.set_launch_phase(LaunchPhase::Idle, 0.0, cx);
                    state.refresh_instances(layout.clone(), cx);
                });
                cx.update(|cx| {
                    if AppState::is_in_tray(cx) {
                        AppState::restore_from_tray(cx);
                    }
                });
                if let Some(status) = exit_status
                    && !status.success
                    && !status.killed
                {
                    cx.update(|cx| {
                        let code = status
                            .exit_code
                            .map(|c| format!(" ({c})"))
                            .unwrap_or_default();
                        AppState::push_toast(
                            cx,
                            ToastKind::Error,
                            format!("{}{}", t!("home.exited_abnormal"), code),
                        );
                    });
                }
            },
            cx,
        );
    });
    let _ = weak_versions.update(cx, |s, cx| {
        s.set_launch_phase(LaunchPhase::Running, 1.0, cx);
    });
    cx.update(|cx| AppState::push_toast(cx, ToastKind::Success, t!("home.running").to_string()));
}

async fn await_core_task<T: 'static>(
    task: Option<
        gpui_kit::Task<std::result::Result<silex_core::Result<T>, tokio::task::JoinError>>,
    >,
    weak_versions: &WeakEntity<InstanceStoreState>,
    cx: &mut AsyncApp,
) -> Option<T> {
    let Some(task) = task else {
        reset_on_error(weak_versions, t!("home.launch_failed").to_string(), cx);
        return None;
    };
    match task.await {
        Ok(Ok(value)) => Some(value),
        Ok(Err(CoreError::Cancelled)) => {
            reset_idle(weak_versions, cx);
            None
        }
        Ok(Err(CoreError::JavaVersionMismatch { required, found })) => {
            let detail = localize_core_error(&CoreError::JavaVersionMismatch { required, found });
            let guide = t!("settings.java_launch_guide_toast", required = required).to_string();
            let _ = weak_versions.update(cx, |state, cx| {
                state.last_error = Some(detail);
                state.set_launch_phase(LaunchPhase::Idle, 0.0, cx);
            });
            cx.update(|cx| {
                AppState::push_toast(cx, ToastKind::Error, guide);
                AppState::open_java_download_guide(cx, required);
            });
            None
        }
        Ok(Err(err)) => {
            reset_on_error(weak_versions, localize_core_error(&err), cx);
            None
        }
        Err(err) => {
            reset_on_error(weak_versions, err.to_string(), cx);
            None
        }
    }
}

fn reset_idle(weak: &WeakEntity<InstanceStoreState>, cx: &mut AsyncApp) {
    let _ = weak.update(cx, |state, cx| {
        state.set_launch_phase(LaunchPhase::Idle, 0.0, cx);
    });
}

fn reset_on_error(weak: &WeakEntity<InstanceStoreState>, message: String, cx: &mut AsyncApp) {
    let _ = weak.update(cx, |state, cx| {
        state.last_error = Some(message.clone());
        state.set_launch_phase(LaunchPhase::Idle, 0.0, cx);
    });
    cx.update(|cx| {
        AppState::push_toast(cx, ToastKind::Error, message);
    });
}

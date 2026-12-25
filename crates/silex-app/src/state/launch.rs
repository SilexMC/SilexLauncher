//! 一键启动全流程异步编排控制器（凭据校验 -> Java 匹配 -> Natives 解压 -> 进程托管）。
//!
//! 视图层严禁直接拼装核心启动逻辑，所有启动、取消与强杀操作均经本模块派发至 `TokioRuntime`。

use std::path::Path;
use std::sync::Arc;

use gpui_kit::{App, AsyncApp, Entity, WeakEntity};
use rust_i18n::t;
use silex_core::CoreError;
use silex_core::auth::{AccountKind, AccountService, AccountSummary};
use silex_core::config::{AppConfig, LauncherPaths};
use silex_core::instance::{InstanceSummary, ResolvedInstanceSettings};
use silex_core::java::{
    JavaDetector, JavaInstallation, SystemJavaDetector, inspect_java_executable,
    select_java_for_version,
};
use silex_core::launch::{
    AuthlibInjectorSpec, DEFAULT_LAUNCHER_NAME, DEFAULT_LOG_CHANNEL_CAPACITY, LaunchAuthContext,
    LaunchOptions, build_launch_command, ensure_authlib_injector_jar, spawn_game_process,
};
use silex_core::minecraft::{
    NativesExtractOptions, RuleContext, VersionMetadata, prepare_natives, resolve_libraries,
};
use silex_core::net::{
    DefaultMirrorProvider, DownloaderConfig, HttpClientOptions, MirrorProvider, build_http_client,
};
use tokio::sync::Mutex;
use tokio_util::sync::CancellationToken;

use crate::runtime::TokioRuntime;
use crate::state::accounts::AddAccountTab;
use crate::state::app::{AppState, ToastKind};
use crate::state::logs::LogStore;
use crate::state::versions::{LaunchPhase, VersionStoreState};

/// 触发当前活跃实例的一键启动流程。
pub(crate) fn start_launch(cx: &mut App) {
    let (versions, logs, accounts, config, paths, account_service) = {
        let app = cx.global::<AppState>();
        (
            app.versions.clone(),
            app.logs.clone(),
            app.accounts.clone(),
            app.config.clone(),
            app.paths.clone(),
            app.account_service.clone(),
        )
    };

    let current_phase = versions.read(cx).launch_phase;
    if current_phase != LaunchPhase::Idle {
        focus_log_window_or_toast(cx);
        return;
    }

    let Some(instance) = versions.read(cx).active_instance().cloned() else {
        AppState::push_toast(cx, ToastKind::Warning, t!("home.no_instance").to_string());
        return;
    };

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

    let versions_for_task = versions.clone();
    versions.update(cx, |state, cx| {
        state.set_launch_phase(LaunchPhase::Auth, 0.15, cx);
        let task = cx.spawn(
            async move |weak: WeakEntity<VersionStoreState>, cx: &mut AsyncApp| {
                run_launch_pipeline(
                    weak,
                    logs,
                    instance,
                    account,
                    config,
                    paths,
                    account_service,
                    cancel_for_pipeline,
                    cx,
                )
                .await;
            },
        );
        state.bind_launch_task(cancel, task, cx);
    });
    let _ = versions_for_task;
}

/// 取消正在准备中的启动流程，或强杀正在运行的游戏进程。
pub(crate) fn cancel_or_kill_launch(cx: &mut App) {
    let (versions, logs) = {
        let app = cx.global::<AppState>();
        (app.versions.clone(), app.logs.clone())
    };

    let phase = versions.read(cx).launch_phase;
    match phase {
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
    crate::pages::logs::open_or_focus_log_window(cx);
}

#[allow(clippy::too_many_arguments)]
async fn run_launch_pipeline(
    weak_versions: WeakEntity<VersionStoreState>,
    logs: Entity<LogStore>,
    instance: InstanceSummary,
    account: AccountSummary,
    config: AppConfig,
    paths: LauncherPaths,
    account_service: Arc<Mutex<AccountService>>,
    cancel: CancellationToken,
    cx: &mut AsyncApp,
) {
    // 阶段 1：账号凭据与可选 authlib-injector 准备。
    let auth_cancel = cancel.clone();
    let auth_cfg = config.clone();
    let auth_task = cx.update(|cx| {
        TokioRuntime::spawn(cx, async move {
            prepare_auth(&paths, &auth_cfg, account_service, account, auth_cancel).await
        })
    });
    let Some(auth) = await_core_task(auth_task, &weak_versions, cx).await else {
        return;
    };
    if cancel.is_cancelled() {
        reset_idle(&weak_versions, cx);
        return;
    }

    let _ = weak_versions.update(cx, |s, cx| s.set_launch_phase(LaunchPhase::Java, 0.5, cx));

    // 阶段 2 & 3：解析元数据、匹配 Java、解压 natives 并启动进程。
    let mc_root = config.minecraft_dir;
    let isolation = silex_core::config::IsolationPolicy::Isolated;
    let spawn_task = cx.update(|cx| {
        TokioRuntime::spawn(cx, async move {
            tokio::task::spawn_blocking(move || {
                prepare_and_spawn(&mc_root, isolation, &instance, auth, &cancel)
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

    // 阶段 4：挂载进程句柄与 60ms 脱敏日志泵，并在进程退出时重置启动状态。
    let weak_on_exit = weak_versions.clone();
    logs.update(cx, |store, cx| {
        store.clear(cx);
        store.attach_process(
            spawned.handle,
            spawned.logs,
            move |exit_status, cx| {
                reset_idle(&weak_on_exit, cx);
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
    weak_versions: &WeakEntity<VersionStoreState>,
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

async fn prepare_auth(
    paths: &LauncherPaths,
    config: &AppConfig,
    account_service: Arc<Mutex<AccountService>>,
    account: AccountSummary,
    cancel: CancellationToken,
) -> silex_core::Result<LaunchAuthContext> {
    if cancel.is_cancelled() {
        return Err(CoreError::Cancelled);
    }
    if matches!(account.kind, AccountKind::Offline) {
        return Ok(LaunchAuthContext {
            account,
            access_token: None,
            authlib_injector: None,
        });
    }

    let secrets = {
        let service = account_service.lock().await;
        service.load_secrets(account.record_id)?
    };
    let access_token = secrets.and_then(|s| s.access_token);

    let authlib_injector = if matches!(account.kind, AccountKind::Yggdrasil { .. }) {
        let client = build_http_client(&HttpClientOptions::from_app_config(config))?;
        let mirror: Arc<dyn MirrorProvider> =
            Arc::new(DefaultMirrorProvider::new(config.mirror.clone()));
        let downloader_cfg = DownloaderConfig {
            max_concurrency: config.max_concurrent_downloads.max(1),
            ..DownloaderConfig::default()
        };
        let prepared = ensure_authlib_injector_jar(
            &paths.cache_dir,
            client,
            mirror,
            downloader_cfg,
            cancel,
            None,
        )
        .await?;
        AuthlibInjectorSpec::from_account(&account, prepared.jar_path)
    } else {
        None
    };

    Ok(LaunchAuthContext {
        account,
        access_token,
        authlib_injector,
    })
}

fn prepare_and_spawn(
    mc_root: &Path,
    isolation: silex_core::config::IsolationPolicy,
    instance: &InstanceSummary,
    auth: LaunchAuthContext,
    cancel: &CancellationToken,
) -> silex_core::Result<silex_core::launch::SpawnedGameProcess> {
    if cancel.is_cancelled() {
        return Err(CoreError::Cancelled);
    }
    let resolved_instance = instance.config.resolve(mc_root, &instance.id, isolation)?;
    let version_meta = VersionMetadata::load_from_file(&instance.version_json_path)?;
    let required_java = version_meta.required_java_major_version();
    let java = resolve_java(&resolved_instance, required_java)?;

    if cancel.is_cancelled() {
        return Err(CoreError::Cancelled);
    }
    let rule_context = RuleContext::current();
    let libraries_dir = mc_root.join("libraries");
    let resolved_libs = resolve_libraries(&version_meta.libraries, &rule_context, &libraries_dir)?;
    let natives_report = prepare_natives(
        mc_root,
        &version_meta.id,
        &resolved_libs,
        NativesExtractOptions::default(),
    )?;

    if cancel.is_cancelled() {
        return Err(CoreError::Cancelled);
    }
    let options = LaunchOptions {
        mc_root: mc_root.to_path_buf(),
        version: version_meta,
        instance: resolved_instance,
        java,
        auth,
        natives_dir: natives_report.natives_dir,
        rule_context,
        launcher_name: DEFAULT_LAUNCHER_NAME.to_owned(),
        launcher_version: env!("CARGO_PKG_VERSION").to_owned(),
        quick_play_singleplayer: None,
    };
    let command = build_launch_command(&options)?;
    spawn_game_process(&command, DEFAULT_LOG_CHANNEL_CAPACITY)
}

fn resolve_java(
    instance: &ResolvedInstanceSettings,
    required_major: u32,
) -> silex_core::Result<JavaInstallation> {
    if let Some(explicit) = instance.java_path.as_deref() {
        let java = inspect_java_executable(explicit).ok_or_else(|| CoreError::InvalidConfig {
            detail: format!("invalid_java_path:{}", explicit.display()),
        })?;
        java.ensure_compatible_with(required_major)?;
        return Ok(java);
    }
    let installations = SystemJavaDetector.detect()?;
    select_java_for_version(&installations, required_major).cloned()
}

fn reset_idle(weak: &WeakEntity<VersionStoreState>, cx: &mut AsyncApp) {
    let _ = weak.update(cx, |state, cx| {
        state.set_launch_phase(LaunchPhase::Idle, 0.0, cx);
    });
}

fn reset_on_error(weak: &WeakEntity<VersionStoreState>, message: String, cx: &mut AsyncApp) {
    let _ = weak.update(cx, |state, cx| {
        state.last_error = Some(message.clone());
        state.set_launch_phase(LaunchPhase::Idle, 0.0, cx);
    });
    cx.update(|cx| {
        AppState::push_toast(cx, ToastKind::Error, message);
    });
}

/// 将 `silex-core` 强类型错误映射为面向玩家的本地化友好文案。
pub(crate) fn localize_core_error(err: &CoreError) -> String {
    match err {
        CoreError::KeyringUnavailable { .. } => t!("errors.keyring_unavailable").to_string(),
        CoreError::JavaVersionMismatch { required, found } => {
            format!("{} (Java {required} / {found})", t!("errors.java_mismatch"))
        }
        CoreError::Mirror { .. } | CoreError::DownloadFailed { .. } => {
            t!("errors.network_failed").to_string()
        }
        CoreError::InvalidConfig { detail } => {
            if let Some(path) = detail.strip_prefix("invalid_java_path:") {
                format!("{}: {path}", t!("errors.invalid_custom_java"))
            } else {
                format!("{}: {}", t!("home.launch_failed"), err)
            }
        }
        _ => format!("{}: {}", t!("home.launch_failed"), err),
    }
}

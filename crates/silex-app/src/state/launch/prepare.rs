//! 启动管线后台准备辅助（凭据鉴权、Java 匹配、Natives 解压与进程拉起）。

use std::fs;
use std::sync::Arc;

use rust_i18n::t;
use silex_core::CoreError;
use silex_core::auth::{AccountKind, AccountService, AccountSummary};
use silex_core::config::{AppConfig, LauncherPaths, StorageLayout};
use silex_core::instance::{InstanceManager, InstanceRecord, ResolvedInstanceSettings};
use silex_core::java::{
    JavaDetector, JavaInstallation, SystemJavaDetector, inspect_java_executable,
    select_java_for_version,
};
use silex_core::launch::{
    AuthlibInjectorSpec, DEFAULT_LOG_CHANNEL_CAPACITY, LaunchAuthContext, LaunchOptions,
    SpawnedGameProcess, build_launch_command, ensure_authlib_injector_jar, spawn_instance_process,
};
use silex_core::minecraft::{
    LibraryKind, RuleContext, extract_native_zip, resolve_libraries, resolve_version_metadata,
};
use silex_core::net::{
    DefaultMirrorProvider, DownloaderConfig, HttpClientOptions, MirrorProvider, build_http_client,
};
use tokio::sync::Mutex;
use tokio_util::sync::CancellationToken;

/// 准备账号会话令牌及可选的 `authlib-injector` 注入参数。
pub(super) async fn prepare_auth(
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

/// 方案 A：拍平继承链、匹配 Java、解压 natives 至实例目录并拉起受托管游戏进程。
pub(super) fn prepare_and_spawn(
    layout: &StorageLayout,
    record: &InstanceRecord,
    auth: LaunchAuthContext,
    quick_play_world: Option<String>,
    cancel: &CancellationToken,
) -> silex_core::Result<SpawnedGameProcess> {
    if cancel.is_cancelled() {
        return Err(CoreError::Cancelled);
    }
    let version_id = record.manifest.launch_version_id();
    let version_meta = resolve_version_metadata(&layout.shared_versions_dir(), version_id)?;
    let required_java = version_meta.required_java_major_version();
    let overrides = &record.manifest.overrides;
    let resolved_preview = ResolvedInstanceSettings {
        game_dir: record.instance_dir.clone(),
        isolated: true,
        java_path: overrides.java_path.clone(),
        min_memory_mb: overrides.min_memory_mb.unwrap_or(512),
        max_memory_mb: overrides.max_memory_mb.unwrap_or(2048),
        window_width: overrides.window_width.unwrap_or(854),
        window_height: overrides.window_height.unwrap_or(480),
        custom_jvm_args: overrides.custom_jvm_args.clone(),
    };
    let java = resolve_java(&resolved_preview, required_java)?;

    if cancel.is_cancelled() {
        return Err(CoreError::Cancelled);
    }
    let rule_context = RuleContext::current();
    let libraries_dir = layout.shared_libraries_dir();
    let resolved_libs = resolve_libraries(&version_meta.libraries, &rule_context, &libraries_dir)?;
    let natives_dir = record.natives_dir();
    fs::create_dir_all(&natives_dir).map_err(|source| CoreError::Io {
        path: natives_dir.clone(),
        source,
    })?;
    for lib in resolved_libs
        .iter()
        .filter(|lib| lib.kind == LibraryKind::Native)
    {
        extract_native_zip(&lib.local_path, &natives_dir, &lib.extract_exclude)?;
    }

    if cancel.is_cancelled() {
        return Err(CoreError::Cancelled);
    }
    let mut options = LaunchOptions::for_instance(
        layout,
        record,
        version_meta,
        java,
        auth,
        rule_context,
        env!("CARGO_PKG_VERSION"),
    )?;
    if let Some(world_folder) = quick_play_world {
        options = options.with_quick_play_singleplayer(world_folder);
    }
    let command = build_launch_command(&options)?;
    spawn_instance_process(
        &command,
        InstanceManager::new(layout.clone()),
        record.manifest.id.clone(),
        DEFAULT_LOG_CHANNEL_CAPACITY,
    )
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

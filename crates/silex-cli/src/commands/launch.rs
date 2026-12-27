//! `silex-cli launch` 子命令：完整组装启动命令、准备原生库并托管运行 Minecraft 实例。

use std::path::{Path, PathBuf};
use std::sync::Arc;

use clap::Args;
use silex_core::auth::mc_authkit;
use silex_core::auth::{AccountKind, AccountService, AccountStore, AccountSummary};
use silex_core::config::{AppConfig, ConfigStore, LauncherPaths};
use silex_core::instance::{ResolvedInstanceSettings, load_instance};
use silex_core::java::{
    JavaDetector, JavaInstallation, SystemJavaDetector, inspect_java_executable,
    select_java_for_version,
};
use silex_core::launch::{
    AuthlibInjectorSpec, DEFAULT_LAUNCHER_NAME, DEFAULT_LOG_CHANNEL_CAPACITY, GameLogLevel,
    LaunchAuthContext, LaunchOptions, LogStream, build_launch_command, ensure_authlib_injector_jar,
    spawn_game_process,
};
use silex_core::minecraft::{
    NativesExtractOptions, RuleContext, VersionMetadata, prepare_natives, resolve_libraries,
};
use silex_core::net::{
    DefaultMirrorProvider, DownloaderConfig, HttpClientOptions, MirrorProvider, build_http_client,
};
use silex_core::{CoreError, Result};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

/// `launch` 子命令参数定义。
#[derive(Debug, Args)]
pub(crate) struct LaunchArgs {
    /// 目标本地已安装的 Minecraft 版本 ID（例如 `1.21.4`、`1.8.9`）。
    pub(crate) version: String,
    /// 可选覆写 `.minecraft` 根目录。
    #[arg(long)]
    pub(crate) mc_dir: Option<PathBuf>,
    /// 可选手动指定 Java 可执行文件路径。
    #[arg(long)]
    pub(crate) java: Option<PathBuf>,
    /// 可选直接使用临时离线账号启动（绕过 OS Keyring，便于本地调试）。
    #[arg(long)]
    pub(crate) offline: Option<String>,
    /// 仅执行启动准备与命令构建并输出脱敏命令预览，不实际拉起游戏进程。
    #[arg(long)]
    pub(crate) dry_run: bool,
    /// 启动前清空并重新解压版本 `natives/` 目录。
    #[arg(long)]
    pub(crate) clean_natives: bool,
    /// 可选快捷启动指定单人世界目录名（仅 Minecraft 1.20+）。
    #[arg(long)]
    pub(crate) quick_play_world: Option<String>,
}

/// 执行 `launch` 子命令。
pub(crate) async fn run(args: LaunchArgs) -> Result<()> {
    let paths = LauncherPaths::resolve()?;
    let config = ConfigStore::from_paths(&paths).load()?.config;
    let mc_root = args.mc_dir.unwrap_or_else(|| config.minecraft_dir.clone());

    let isolation = silex_core::config::IsolationPolicy::Isolated;
    let instance_summary = load_instance(&mc_root, &args.version, isolation)?;
    let resolved_instance =
        instance_summary
            .config
            .resolve(&mc_root, &instance_summary.id, isolation)?;
    let version_meta = VersionMetadata::load_from_file(&instance_summary.version_json_path)?;

    let required_java = version_meta.required_java_major_version();
    let java = resolve_java(args.java.as_deref(), &resolved_instance, required_java)?;

    let auth = resolve_auth(&paths, &config, args.offline.as_deref()).await?;

    let rule_context = RuleContext::current();
    let libraries_dir = mc_root.join("libraries");
    let resolved_libs = resolve_libraries(&version_meta.libraries, &rule_context, &libraries_dir)?;
    let natives_report = prepare_natives(
        &mc_root,
        &version_meta.id,
        &resolved_libs,
        NativesExtractOptions {
            clean_before_extract: args.clean_natives,
        },
    )?;

    let options = LaunchOptions {
        mc_root: mc_root.clone(),
        version: version_meta,
        instance: resolved_instance,
        java: java.clone(),
        auth,
        natives_dir: natives_report.natives_dir,
        rule_context,
        launcher_name: DEFAULT_LAUNCHER_NAME.to_owned(),
        launcher_version: env!("CARGO_PKG_VERSION").to_owned(),
        quick_play_singleplayer: args.quick_play_world.clone(),
        custom_version_type: None,
        fullscreen: false,
        extra_game_args: Vec::new(),
        lock_memory: false,
    };
    let command = build_launch_command(&options)?;

    println!("实例版本: {}", instance_summary.id);
    println!("游戏目录: {}", command.working_dir().display());
    println!(
        "选用 Java: {} (Java {})",
        java.executable.display(),
        java.major_version
    );
    println!(
        "已准备 natives 文件数: {}",
        natives_report.extracted_files.len()
    );
    println!("脱敏启动命令预览:\n{}", command.redacted_command_line());

    if args.dry_run {
        println!("[dry-run] 已完成启动前准备，未实际拉起游戏进程。");
        return Ok(());
    }

    let mut spawned = spawn_game_process(&command, DEFAULT_LOG_CHANNEL_CAPACITY)?;
    if let Some(pid) = spawned.handle.pid() {
        println!("游戏进程已启动 (PID={pid})，开始实时输出脱敏日志...");
    } else {
        println!("游戏进程已启动，开始实时输出脱敏日志...");
    }

    while let Some(event) = spawned.logs.recv().await {
        println!(
            "[{}][{}] {}",
            stream_label(event.stream),
            level_label(event.level),
            event.message
        );
    }

    let exit_status = spawned.handle.wait().await?;
    println!(
        "游戏进程已退出: exit_code={:?}, success={}, killed={}",
        exit_status.exit_code, exit_status.success, exit_status.killed
    );
    Ok(())
}

/// 按“命令行覆写 -> 单版本配置 -> 本机自动探测”顺序解析并校验目标 Java 运行时。
fn resolve_java(
    cli_java: Option<&Path>,
    instance: &ResolvedInstanceSettings,
    required_major: u32,
) -> Result<JavaInstallation> {
    if let Some(explicit) = cli_java.or(instance.java_path.as_deref()) {
        let java = inspect_java_executable(explicit).ok_or_else(|| CoreError::InvalidConfig {
            detail: format!(
                "invalid or unreadable java executable: {}",
                explicit.display()
            ),
        })?;
        java.ensure_compatible_with(required_major)?;
        return Ok(java);
    }
    let installations = SystemJavaDetector.detect()?;
    select_java_for_version(&installations, required_major).cloned()
}

/// 解析本次启动使用的账号凭据与可选 `authlib-injector` 注入配置。
async fn resolve_auth(
    paths: &LauncherPaths,
    config: &AppConfig,
    offline_username: Option<&str>,
) -> Result<LaunchAuthContext> {
    if let Some(username) = offline_username {
        let offline = mc_authkit::offline::authenticate(username)?;
        let account = AccountSummary {
            record_id: Uuid::new_v4(),
            username: offline.username,
            profile_uuid: offline.uuid,
            kind: AccountKind::Offline,
            skin_url: None,
            token_expires_at: None,
            offline_skin_id: None,
            offline_skin_variant: None,
        };
        return Ok(LaunchAuthContext {
            account,
            access_token: None,
            authlib_injector: None,
        });
    }

    let store = AccountStore::from_paths(paths);
    let service = AccountService::with_os_keyring(store);
    let account = service
        .active_account()?
        .ok_or_else(|| CoreError::InvalidConfig {
            detail:
                "no active account found; login via `silex-cli auth` or pass `--offline <username>`"
                    .to_owned(),
        })?;
    let secrets = service.load_secrets(account.record_id)?;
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
            CancellationToken::new(),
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

/// 返回输出流标签文本。
fn stream_label(stream: LogStream) -> &'static str {
    match stream {
        LogStream::Stdout => "STDOUT",
        LogStream::Stderr => "STDERR",
    }
}

/// 返回日志级别标签文本。
fn level_label(level: GameLogLevel) -> &'static str {
    match level {
        GameLogLevel::Info => "INFO",
        GameLogLevel::Warn => "WARN",
        GameLogLevel::Error => "ERROR",
        GameLogLevel::Debug => "DEBUG",
        GameLogLevel::Unknown => "UNKNOWN",
    }
}

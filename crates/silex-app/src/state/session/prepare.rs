//! 启动管线后台准备辅助（凭据鉴权、Java 匹配、Natives 解压与进程拉起）。

use std::sync::Arc;

use rust_i18n::t;
use silex_core::CoreError;
use silex_core::auth::{AccountKind, AccountService, AccountSummary};
use silex_core::config::{
    AppConfig, GameLanguageSyncMode, GlobalLaunchConfig, JavaSettingsConfig, LauncherPaths,
    StorageLayout, WindowSizePreset,
};
use silex_core::instance::{InstanceManager, InstanceRecord, ResolvedInstanceSettings};
use silex_core::java::{
    JavaInstallation, detect_all_javas, inspect_java_executable, select_java_for_version,
};
use silex_core::launch::{
    AuthlibInjectorSpec, DEFAULT_LOG_CHANNEL_CAPACITY, LaunchAuthContext, LaunchOptions,
    OfflineSkinProfile, OfflineSkinServer, SpawnedGameProcess, build_launch_command,
    ensure_authlib_injector_jar, spawn_instance_process,
};
use silex_core::minecraft::{
    NativesExtractOptions, RuleContext, format_minecraft_lang_code, prepare_natives_to_dir,
    resolve_libraries, resolve_version_metadata,
};
use silex_core::net::{
    DefaultMirrorProvider, DownloaderConfig, HttpClientOptions, MirrorProvider, build_http_client,
};
use silex_core::skin::SkinStore;
use tokio::sync::Mutex;
use tokio_util::sync::CancellationToken;

/// 准备完成的启动认证上下文与可选离线皮肤本地服务句柄。
pub(super) struct PreparedLaunchAuth {
    pub(super) context: LaunchAuthContext,
    /// 若离线账号绑定了本地皮肤，则持有正在运行的本机回环 Yggdrasil 服务；释放时自动关闭。
    pub(super) offline_skin_server: Option<OfflineSkinServer>,
}

/// 准备账号会话令牌及可选的 `authlib-injector` 注入参数。
pub(super) async fn prepare_auth(
    paths: &LauncherPaths,
    config: &AppConfig,
    account_service: Arc<Mutex<AccountService>>,
    account: AccountSummary,
    cancel: CancellationToken,
) -> silex_core::Result<PreparedLaunchAuth> {
    if cancel.is_cancelled() {
        return Err(CoreError::Cancelled);
    }
    if matches!(account.kind, AccountKind::Offline) {
        let (authlib_injector, offline_skin_server) =
            prepare_offline_skin_injection(paths, config, &account, cancel).await?;
        return Ok(PreparedLaunchAuth {
            context: LaunchAuthContext {
                account,
                access_token: None,
                authlib_injector,
            },
            offline_skin_server,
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
            Arc::new(DefaultMirrorProvider::from_app_config(config));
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

    Ok(PreparedLaunchAuth {
        context: LaunchAuthContext {
            account,
            access_token,
            authlib_injector,
        },
        offline_skin_server: None,
    })
}

/// 为已绑定本地皮肤的离线账号启动本机回环 Yggdrasil 皮肤服务并准备 `authlib-injector`。
///
/// 若皮肤未绑定、文件缺失或无网且无本地 `authlib-injector` 缓存，则优雅降级为普通离线启动。
async fn prepare_offline_skin_injection(
    paths: &LauncherPaths,
    config: &AppConfig,
    account: &AccountSummary,
    cancel: CancellationToken,
) -> silex_core::Result<(Option<AuthlibInjectorSpec>, Option<OfflineSkinServer>)> {
    let Some(skin_id) = account.offline_skin_id else {
        return Ok((None, None));
    };

    let store = SkinStore::from_paths(paths);
    let skin_data = tokio::task::spawn_blocking(move || {
        let skins = store.load_skins().ok()?;
        let skin = skins.into_iter().find(|s| s.id == skin_id)?;
        let png_bytes = store.read_skin_png_bytes(&skin).ok()?;
        Some((skin, png_bytes))
    })
    .await
    .ok()
    .flatten();

    let Some((skin, png_bytes)) = skin_data else {
        tracing::warn!(
            %skin_id,
            account = %account.username,
            "离线账号绑定的本地皮肤文件不存在，已回退为默认离线启动"
        );
        return Ok((None, None));
    };

    let client = match build_http_client(&HttpClientOptions::from_app_config(config)) {
        Ok(c) => c,
        Err(err) => {
            tracing::warn!(%err, "构造 HTTP 客户端失败，跳过离线皮肤注入");
            return Ok((None, None));
        }
    };
    let mirror: Arc<dyn MirrorProvider> = Arc::new(DefaultMirrorProvider::from_app_config(config));
    let downloader_cfg = DownloaderConfig {
        max_concurrency: config.max_concurrent_downloads.max(1),
        ..DownloaderConfig::default()
    };

    let prepared = match ensure_authlib_injector_jar(
        &paths.cache_dir,
        client,
        mirror,
        downloader_cfg,
        cancel,
        None,
    )
    .await
    {
        Ok(p) => p,
        Err(CoreError::Cancelled) => return Err(CoreError::Cancelled),
        Err(err) => {
            tracing::warn!(
                %err,
                "准备 authlib-injector 失败（可能处于无网环境且无本地缓存），已回退为默认离线启动"
            );
            return Ok((None, None));
        }
    };

    let variant = account.offline_skin_variant.unwrap_or(skin.variant);
    let server = match OfflineSkinServer::start(OfflineSkinProfile {
        username: account.username.clone(),
        profile_uuid: account.profile_uuid,
        skin_sha256: skin.sha256,
        skin_png_bytes: Arc::new(png_bytes),
        variant,
    })
    .await
    {
        Ok(srv) => srv,
        Err(err) => {
            tracing::warn!(%err, "启动本地离线皮肤服务失败，已回退为默认离线启动");
            return Ok((None, None));
        }
    };

    let spec = server.authlib_injector_spec(prepared.jar_path);
    tracing::info!(
        account = %account.username,
        api_root = %server.api_root(),
        "离线账号本地皮肤服务已就绪，将通过 authlib-injector 注入游戏"
    );
    Ok((Some(spec), Some(server)))
}

/// 方案 A：拍平继承链、匹配 Java、解压 natives 至实例目录并拉起受托管游戏进程。
#[allow(clippy::too_many_arguments)]
pub(super) fn prepare_and_spawn(
    layout: &StorageLayout,
    record: &InstanceRecord,
    launch_cfg: &GlobalLaunchConfig,
    java_cfg: &JavaSettingsConfig,
    game_language_sync: Option<(&'static str, GameLanguageSyncMode)>,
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
    let resolved_preview = record
        .manifest
        .overrides
        .resolve_for_instance(record.instance_dir.clone())?;
    let mut java = resolve_java(layout, &resolved_preview, java_cfg, required_java)?;
    apply_prefer_java_exe(&mut java, launch_cfg.prefer_java_exe);
    apply_windows_gpu_preference(&java.executable, launch_cfg.high_perf_gpu);

    if cancel.is_cancelled() {
        return Err(CoreError::Cancelled);
    }
    let rule_context = RuleContext::current();
    let libraries_dir = layout.shared_libraries_dir();
    let resolved_libs = resolve_libraries(&version_meta.libraries, &rule_context, &libraries_dir)?;
    prepare_natives_to_dir(
        &record.natives_dir(),
        &resolved_libs,
        NativesExtractOptions::default(),
    )?;

    if cancel.is_cancelled() {
        return Err(CoreError::Cancelled);
    }
    if let Some((base_lang, sync_mode)) = game_language_sync {
        let mc_version = if !record.manifest.mc_version.trim().is_empty() {
            record.manifest.mc_version.as_str()
        } else {
            version_meta.effective_jar_id()
        };
        let formatted_lang = format_minecraft_lang_code(base_lang, mc_version);
        apply_game_language(&record.instance_dir, &formatted_lang, sync_mode);
    }
    run_pre_launch_command(&launch_cfg.pre_launch_command, &record.instance_dir);

    let java_arch = java.arch;
    let mut options = LaunchOptions::for_instance(
        layout,
        record,
        version_meta,
        java,
        auth,
        rule_context,
        env!("CARGO_PKG_VERSION"),
    )?;

    // 将全局启动设置（内存、窗口、自定义信息、高级参数）合并到未覆写的实例字段中。
    if launch_cfg.memory_auto {
        if let Some(sys_mem) = silex_core::platform::memory::probe_system_memory() {
            let profile = silex_core::platform::memory::InstanceMemoryProfile::from_instance_dir(
                &record.instance_dir,
                Some(java_arch),
            );
            let rec = sys_mem.recommend_for(&profile);
            tracing::info!(
                instance = %record.manifest.id,
                mod_count = profile.mod_count,
                has_shaders = profile.has_shaders,
                java_arch = %java_arch,
                total_mb = sys_mem.total_mb,
                available_mb = sys_mem.available_mb,
                reserved_headroom_mb = rec.reserved_headroom_mb,
                recommended_max_mb = rec.max_mb,
                recommended_min_mb = rec.min_mb,
                clamped_by_32bit = rec.clamped_by_32bit,
                constrained_by_available = rec.constrained_by_available,
                "auto memory allocation computed"
            );
            if record.manifest.overrides.max_memory_mb.is_none() {
                options.instance.max_memory_mb = rec.max_mb;
            }
            if record.manifest.overrides.min_memory_mb.is_none() {
                options.instance.min_memory_mb = rec.min_mb.min(options.instance.max_memory_mb);
            }
        }
    } else {
        if record.manifest.overrides.max_memory_mb.is_none() {
            options.instance.max_memory_mb = launch_cfg.memory_max_mb.max(512);
        }
        if record.manifest.overrides.min_memory_mb.is_none() {
            options.instance.min_memory_mb =
                launch_cfg.memory_min_mb.min(options.instance.max_memory_mb);
        }
    }
    options.lock_memory = launch_cfg.lock_memory;

    match launch_cfg.window_size {
        WindowSizePreset::Default => {}
        WindowSizePreset::Fullscreen => {
            options.fullscreen = true;
        }
        WindowSizePreset::Custom { width, height } => {
            if record.manifest.overrides.window_width.is_none() && width > 0 {
                options.instance.window_width = width;
            }
            if record.manifest.overrides.window_height.is_none() && height > 0 {
                options.instance.window_height = height;
            }
        }
    }

    let custom_info = launch_cfg.custom_info.trim();
    if !custom_info.is_empty() {
        options.custom_version_type = Some(custom_info.to_owned());
    }

    if options.instance.custom_jvm_args.is_empty() {
        options.instance.custom_jvm_args = launch_cfg
            .jvm_args
            .split_whitespace()
            .map(str::to_owned)
            .collect();
    }
    options.extra_game_args = launch_cfg
        .game_args
        .split_whitespace()
        .map(str::to_owned)
        .collect();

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

#[cfg(target_os = "windows")]
fn apply_prefer_java_exe(java: &mut JavaInstallation, prefer_java_exe: bool) {
    let Some(name) = java.executable.file_name().and_then(|n| n.to_str()) else {
        return;
    };
    let target = if prefer_java_exe && name.eq_ignore_ascii_case("javaw.exe") {
        java.executable.with_file_name("java.exe")
    } else if !prefer_java_exe && name.eq_ignore_ascii_case("java.exe") {
        java.executable.with_file_name("javaw.exe")
    } else {
        return;
    };
    if target.is_file() {
        java.executable = target;
    }
}

#[cfg(not(target_os = "windows"))]
fn apply_prefer_java_exe(_java: &mut JavaInstallation, _prefer_java_exe: bool) {}

#[cfg(target_os = "windows")]
fn apply_windows_gpu_preference(java_exe: &std::path::Path, high_perf: bool) {
    use winreg::RegKey;
    use winreg::enums::HKEY_CURRENT_USER;

    let Ok(full_path) = std::fs::canonicalize(java_exe) else {
        return;
    };
    let path_str = full_path
        .to_string_lossy()
        .trim_start_matches(r"\\?\")
        .to_owned();
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    if let Ok((key, _)) = hkcu.create_subkey(r"Software\Microsoft\DirectX\UserGpuPreferences") {
        let value = if high_perf {
            "GpuPreference=2;"
        } else {
            "GpuPreference=0;"
        };
        let _ = key.set_value(path_str, &value);
    }
}

#[cfg(not(target_os = "windows"))]
fn apply_windows_gpu_preference(_java_exe: &std::path::Path, _high_perf: bool) {}

fn apply_game_language(instance_dir: &std::path::Path, mc_lang: &str, mode: GameLanguageSyncMode) {
    if matches!(mode, GameLanguageSyncMode::Off) {
        return;
    }

    let options_path = instance_dir.join("options.txt");
    let target_line = format!("lang:{mc_lang}");

    match mode {
        GameLanguageSyncMode::Off => {}
        GameLanguageSyncMode::FirstLaunchOnly => {
            if options_path.exists() {
                return;
            }
            let _ = std::fs::create_dir_all(instance_dir);
            let _ = std::fs::write(&options_path, format!("{target_line}\n"));
        }
        GameLanguageSyncMode::Always => {
            if let Ok(raw) = std::fs::read_to_string(&options_path) {
                let mut found = false;
                let mut changed = false;
                let mut lines: Vec<String> = raw
                    .lines()
                    .map(|line| {
                        if line.starts_with("lang:") {
                            found = true;
                            if line != target_line {
                                changed = true;
                                target_line.clone()
                            } else {
                                line.to_owned()
                            }
                        } else {
                            line.to_owned()
                        }
                    })
                    .collect();
                if !found {
                    lines.push(target_line);
                    changed = true;
                }
                if changed {
                    let mut out = lines.join("\n");
                    out.push('\n');
                    let _ = std::fs::write(&options_path, out);
                }
            } else {
                let _ = std::fs::create_dir_all(instance_dir);
                let _ = std::fs::write(&options_path, format!("{target_line}\n"));
            }
        }
    }
}

fn run_pre_launch_command(cmd_raw: &str, working_dir: &std::path::Path) {
    let trimmed = cmd_raw.trim();
    if trimmed.is_empty() {
        return;
    }
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let _ = std::process::Command::new("cmd.exe")
            .args(["/C", trimmed])
            .current_dir(working_dir)
            .creation_flags(CREATE_NO_WINDOW)
            .status();
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = std::process::Command::new("sh")
            .args(["-c", trimmed])
            .current_dir(working_dir)
            .status();
    }
}

fn resolve_java(
    layout: &StorageLayout,
    instance: &ResolvedInstanceSettings,
    java_cfg: &JavaSettingsConfig,
    required_major: u32,
) -> silex_core::Result<JavaInstallation> {
    if let Some(explicit) = instance.java_path.as_deref() {
        let java = inspect_java_executable(explicit).ok_or_else(|| CoreError::InvalidConfig {
            detail: format!("invalid_java_path:{}", explicit.display()),
        })?;
        java.ensure_compatible_with(required_major)?;
        return Ok(java);
    }
    if !java_cfg.auto_select
        && let Some(selected) = java_cfg.selected_java_path.as_deref()
    {
        let java = inspect_java_executable(selected).ok_or_else(|| CoreError::InvalidConfig {
            detail: format!("invalid_java_path:{}", selected.display()),
        })?;
        java.ensure_compatible_with(required_major)?;
        return Ok(java);
    }
    let mut installations = detect_all_javas(&layout.shared_runtimes_dir())?;
    for custom_path in &java_cfg.custom_java_paths {
        if let Some(java) = inspect_java_executable(custom_path)
            && !installations
                .iter()
                .any(|j| j.executable == java.executable)
        {
            installations.push(java);
        }
    }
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    struct TempDirGuard(PathBuf);

    impl TempDirGuard {
        fn new(name: &str) -> Self {
            let dir =
                std::env::temp_dir().join(format!("silex-prepare-{name}-{}", uuid::Uuid::new_v4()));
            std::fs::create_dir_all(&dir).expect("create temp dir");
            Self(dir)
        }
    }

    impl Drop for TempDirGuard {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn apply_game_language_off_never_creates_or_modifies_options() {
        let dir = TempDirGuard::new("lang-off");
        apply_game_language(&dir.0, "zh_cn", GameLanguageSyncMode::Off);
        assert!(!dir.0.join("options.txt").exists());

        std::fs::write(dir.0.join("options.txt"), "lang:en_us\nfov:0.5\n").unwrap();
        apply_game_language(&dir.0, "zh_cn", GameLanguageSyncMode::Off);
        let content = std::fs::read_to_string(dir.0.join("options.txt")).unwrap();
        assert_eq!(content, "lang:en_us\nfov:0.5\n");
    }

    #[test]
    fn apply_game_language_first_launch_only_respects_existing_options() {
        let dir = TempDirGuard::new("lang-first");
        apply_game_language(&dir.0, "zh_CN", GameLanguageSyncMode::FirstLaunchOnly);
        let initial = std::fs::read_to_string(dir.0.join("options.txt")).unwrap();
        assert_eq!(initial, "lang:zh_CN\n");

        // 玩家在游戏内修改为英文后，再次启动不应被覆写。
        std::fs::write(dir.0.join("options.txt"), "fov:0.5\nlang:en_US\n").unwrap();
        apply_game_language(&dir.0, "zh_CN", GameLanguageSyncMode::FirstLaunchOnly);
        let after = std::fs::read_to_string(dir.0.join("options.txt")).unwrap();
        assert_eq!(after, "fov:0.5\nlang:en_US\n");
    }

    #[test]
    fn apply_game_language_always_overwrites_or_appends_lang_line() {
        let dir = TempDirGuard::new("lang-always");
        apply_game_language(&dir.0, "zh_cn", GameLanguageSyncMode::Always);
        assert_eq!(
            std::fs::read_to_string(dir.0.join("options.txt")).unwrap(),
            "lang:zh_cn\n"
        );

        // 覆盖已有的 lang: 行
        std::fs::write(
            dir.0.join("options.txt"),
            "fov:0.5\nlang:en_us\nmusic:1.0\n",
        )
        .unwrap();
        apply_game_language(&dir.0, "zh_cn", GameLanguageSyncMode::Always);
        assert_eq!(
            std::fs::read_to_string(dir.0.join("options.txt")).unwrap(),
            "fov:0.5\nlang:zh_cn\nmusic:1.0\n"
        );

        // options.txt 缺少 lang: 行时追加
        std::fs::write(dir.0.join("options.txt"), "fov:0.5\n").unwrap();
        apply_game_language(&dir.0, "zh_CN", GameLanguageSyncMode::Always);
        assert_eq!(
            std::fs::read_to_string(dir.0.join("options.txt")).unwrap(),
            "fov:0.5\nlang:zh_CN\n"
        );
    }
}

//! JVM 与游戏启动参数模板引擎。
//!
//! 结合账号凭据、经主版本校验后的 Java、实例配置、单版本元数据、`rules` 上下文与
//! `authlib-injector` 规格，组装 [`LaunchCommand`] 并确保预览与 `Debug` 输出绝不泄露令牌。

use std::fmt;
use std::path::{Path, PathBuf};

use mc_authkit::SecretToken;

use crate::auth::{AccountKind, AccountSummary};
use crate::config::StorageLayout;
use crate::error::{CoreError, Result};
use crate::instance::{InstanceRecord, ResolvedInstanceSettings};
use crate::java::JavaInstallation;
use crate::launch::authlib::AuthlibInjectorSpec;
use crate::minecraft::{OsName, RuleContext, VersionMetadata};
use crate::sys::sanitizer::LogSanitizer;

use super::template::{
    build_classpath, build_placeholders, expand_template, normalize_ignore_list_arg, quote_cli_arg,
    resolve_access_token, should_omit_client_jar, validate_version_id, validate_world_folder,
};

/// 启动器默认标识名称（用于填充 `${launcher_name}` 模板）。
pub const DEFAULT_LAUNCHER_NAME: &str = "SilexLauncher";

/// 启动认证上下文（账号摘要、可选敏感访问令牌与可选外置注入规格）。
#[derive(Debug, Clone)]
pub struct LaunchAuthContext {
    /// 目标启动账号的非敏感摘要。
    pub account: AccountSummary,
    /// 可选的游戏会话访问令牌（离线账号可为 `None`；`Debug` 恒为 `[REDACTED]`）。
    pub access_token: Option<SecretToken>,
    /// Yggdrasil 外置账号所需的 `authlib-injector` 注入配置。
    pub authlib_injector: Option<AuthlibInjectorSpec>,
}

/// 构造完整启动命令所需的全部输入参数。
#[derive(Debug, Clone)]
pub struct LaunchOptions {
    /// Minecraft 根目录（`.minecraft`）。
    pub mc_root: PathBuf,
    /// 目标单版本元数据（`<version>.json`）。
    pub version: VersionMetadata,
    /// 经全局策略与单版本覆写合并后的实例生效配置。
    pub instance: ResolvedInstanceSettings,
    /// 已探测或用户指定的目标 Java 运行时。
    pub java: JavaInstallation,
    /// 本次启动使用的账号认证与注入上下文。
    pub auth: LaunchAuthContext,
    /// 已准备就绪的原生动态库（natives）目录路径。
    pub natives_dir: PathBuf,
    /// 目标平台、架构与特性开关的规则评估上下文。
    pub rule_context: RuleContext,
    /// 填充 `${launcher_name}` 的启动器名称。
    pub launcher_name: String,
    /// 填充 `${launcher_version}` 的启动器版本号。
    pub launcher_version: String,
    /// 可选单人存档快捷启动目录名（仅 Minecraft 1.20+ 支持，注入 `--quickPlaySingleplayer`）。
    pub quick_play_singleplayer: Option<String>,
    /// 可选自定义版本类型信息（覆写 `${version_type}` / `--versionType`，显示在主界面左下角与 F3 左上角）。
    pub custom_version_type: Option<String>,
    /// 是否以全屏模式启动（传入 `--fullscreen`）。
    pub fullscreen: bool,
    /// 追加到游戏参数尾部的额外参数列表。
    pub extra_game_args: Vec<String>,
    /// 是否锁定内存分配（`-Xms = -Xmx`）。
    pub lock_memory: bool,
}

impl LaunchOptions {
    /// 基于方案 A 存储布局与独立实例记录构造启动选项：
    /// - 公共资产（`assets/`、`libraries/`、`versions/`）统一指向 `<silex_root>/shared/`；
    /// - `--gameDir` 恒定指向 `instances/<id>/`；
    /// - `natives_dir` 恒定指向 `instances/<id>/natives/`。
    pub fn for_instance(
        layout: &StorageLayout,
        record: &InstanceRecord,
        version: VersionMetadata,
        java: JavaInstallation,
        auth: LaunchAuthContext,
        rule_context: RuleContext,
    ) -> Result<Self> {
        let instance = record
            .manifest
            .overrides
            .resolve_for_instance(record.instance_dir.clone())?;

        Ok(Self {
            mc_root: layout.shared_dir(),
            version,
            instance,
            java,
            auth,
            natives_dir: record.natives_dir(),
            rule_context,
            launcher_name: DEFAULT_LAUNCHER_NAME.to_owned(),
            launcher_version: env!("CARGO_PKG_VERSION").to_owned(),
            quick_play_singleplayer: None,
            custom_version_type: None,
            fullscreen: false,
            extra_game_args: Vec::new(),
            lock_memory: false,
        })
    }

    /// 覆写启动器版本号（默认取当前 crate 版本号）。
    pub fn with_launcher_version(mut self, launcher_version: impl Into<String>) -> Self {
        self.launcher_version = launcher_version.into();
        self
    }

    /// 配置 1.20+ 单人存档快捷启动（`--quickPlaySingleplayer <world_folder>`）。
    pub fn with_quick_play_singleplayer(mut self, world_folder: impl Into<String>) -> Self {
        self.quick_play_singleplayer = Some(world_folder.into());
        self
    }
}

/// 组装完成的启动命令与配套会话脱敏器（手动实现 `Debug`，仅输出脱敏参数）。
#[derive(Clone)]
pub struct LaunchCommand {
    program: PathBuf,
    working_dir: PathBuf,
    args: Vec<String>,
    sanitizer: LogSanitizer,
}

impl fmt::Debug for LaunchCommand {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LaunchCommand")
            .field("program", &self.program)
            .field("working_dir", &self.working_dir)
            .field("args", &self.sanitized_args())
            .finish()
    }
}

impl LaunchCommand {
    /// 返回目标 Java 可执行文件路径。
    #[must_use]
    pub fn program(&self) -> &Path {
        &self.program
    }

    /// 返回游戏子进程工作目录（即解析后的 `--gameDir`）。
    #[must_use]
    pub fn working_dir(&self) -> &Path {
        &self.working_dir
    }

    /// 返回包含真实令牌的原始参数数组（仅用于直接传递给子进程，禁止输出至日志）。
    #[must_use]
    pub fn raw_args(&self) -> &[String] {
        &self.args
    }

    /// 返回经过 [`LogSanitizer`] 脱敏处理的参数数组，适合界面与日志安全展示。
    #[must_use]
    pub fn sanitized_args(&self) -> Vec<String> {
        self.sanitizer.sanitize_args(&self.args)
    }

    /// 返回包含可执行文件路径与全部脱敏参数的单行命令预览（含空格或引号的参数自动转义）。
    #[must_use]
    pub fn redacted_command_line(&self) -> String {
        let mut parts = Vec::with_capacity(self.args.len() + 1);
        parts.push(quote_cli_arg(&self.program.to_string_lossy()));
        parts.extend(self.sanitized_args().iter().map(|arg| quote_cli_arg(arg)));
        parts.join(" ")
    }

    /// 返回与本次启动绑定的 [`LogSanitizer`] 引用（可用于后续游戏输出流脱敏）。
    #[must_use]
    pub fn sanitizer(&self) -> &LogSanitizer {
        &self.sanitizer
    }
}

/// 根据 [`LaunchOptions`] 校验前置条件并构建完整的 [`LaunchCommand`]。
pub fn build_launch_command(options: &LaunchOptions) -> Result<LaunchCommand> {
    let (ver, inst, auth) = (&options.version, &options.instance, &options.auth);
    if ver.inherits_from.is_some() {
        return Err(CoreError::InvalidMetadata {
            detail: "unresolved version inheritance: resolve inheritsFrom before building launch command".to_owned(),
        });
    }
    validate_version_id(&ver.id)?;
    validate_version_id(ver.effective_jar_id())?;
    options
        .java
        .ensure_compatible_with(ver.required_java_major_version())?;
    if matches!(auth.account.kind, AccountKind::Yggdrasil { .. }) && auth.authlib_injector.is_none()
    {
        return Err(CoreError::InvalidConfig {
            detail: "yggdrasil account requires authlib_injector specification".to_owned(),
        });
    }
    let access_token = resolve_access_token(auth)?;

    let mut ctx = options.rule_context.clone();
    if let Some(world_folder) = options.quick_play_singleplayer.as_deref() {
        validate_world_folder(world_folder)?;
        if !ver.supports_quick_play() {
            return Err(CoreError::InvalidConfig {
                detail: format!(
                    "quick play singleplayer requires Minecraft 1.20+, got '{}'",
                    ver.effective_jar_id()
                ),
            });
        }
        ctx.features
            .insert("is_quick_play_singleplayer".to_owned(), true);
    }
    if inst.window_width > 0 && inst.window_height > 0 {
        ctx.features
            .insert("has_custom_resolution".to_owned(), true);
    }

    let libraries_dir = options.mc_root.join("libraries");
    let assets_dir = options.mc_root.join("assets");
    let cp_sep = match ctx.os_name {
        OsName::Windows => ";",
        OsName::Osx | OsName::Linux => ":",
    };
    let version_jvm = ver.resolved_jvm_arguments(&ctx);
    let omit_client_jar = should_omit_client_jar(ver, &version_jvm);
    let classpath = build_classpath(options, &ctx, &libraries_dir, cp_sep, omit_client_jar)?;
    let vars = build_placeholders(
        options,
        &libraries_dir,
        &assets_dir,
        &classpath,
        cp_sep,
        access_token,
    );

    let mut raw_jvm: Vec<String> = auth
        .authlib_injector
        .as_ref()
        .map(AuthlibInjectorSpec::to_jvm_args)
        .unwrap_or_default();
    let min_mb = if options.lock_memory {
        inst.max_memory_mb
    } else {
        inst.min_memory_mb
    };
    raw_jvm.push(format!("-Xms{}m", min_mb));
    raw_jvm.push(format!("-Xmx{}m", inst.max_memory_mb));
    raw_jvm.extend(inst.custom_jvm_args.iter().cloned());

    if version_jvm.is_empty() {
        if ctx.os_name == OsName::Osx {
            raw_jvm.push("-XstartOnFirstThread".to_owned());
        }
        raw_jvm.extend([
            "-Djava.library.path=${natives_directory}".to_owned(),
            "-cp".to_owned(),
            "${classpath}".to_owned(),
        ]);
    } else {
        raw_jvm.extend(version_jvm);
    }

    let mut args: Vec<String> = raw_jvm
        .iter()
        .map(|a| normalize_ignore_list_arg(expand_template(a, &vars), ver))
        .collect();
    args.push(ver.main_class.clone());
    let mut game_args: Vec<String> = ver
        .resolved_game_arguments(&ctx)
        .iter()
        .map(|a| expand_template(a, &vars))
        .collect();
    if inst.window_width > 0
        && inst.window_height > 0
        && !game_args.iter().any(|a| a == "--width")
        && !game_args.iter().any(|a| a == "--height")
    {
        game_args.extend([
            "--width".to_owned(),
            inst.window_width.to_string(),
            "--height".to_owned(),
            inst.window_height.to_string(),
        ]);
    }
    if options.fullscreen && !game_args.iter().any(|a| a == "--fullscreen") {
        game_args.push("--fullscreen".to_owned());
    }
    if !options.extra_game_args.is_empty() {
        game_args.extend(options.extra_game_args.iter().cloned());
    }
    if let Some(world_folder) = options.quick_play_singleplayer.as_deref()
        && !game_args.iter().any(|a| a == "--quickPlaySingleplayer")
    {
        game_args.extend([
            "--quickPlaySingleplayer".to_owned(),
            world_folder.to_owned(),
        ]);
    }
    args.extend(game_args);
    let mut sanitizer = LogSanitizer::new();
    if access_token != "0" {
        sanitizer.register_secret(access_token);
    }
    Ok(LaunchCommand {
        program: options.java.executable.clone(),
        working_dir: inst.game_dir.clone(),
        args,
        sanitizer,
    })
}

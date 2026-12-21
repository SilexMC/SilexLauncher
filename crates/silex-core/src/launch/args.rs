//! JVM 与游戏启动参数模板引擎。
//!
//! 结合账号凭据、经主版本校验后的 Java、实例配置、单版本元数据、`rules` 上下文与
//! `authlib-injector` 规格，组装 [`LaunchCommand`] 并确保预览与 `Debug` 输出绝不泄露令牌。

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::path::{Component, Path, PathBuf};

use mc_authkit::SecretToken;

use crate::auth::{AccountKind, AccountSummary};
use crate::error::{CoreError, Result};
use crate::instance::ResolvedInstanceSettings;
use crate::java::JavaInstallation;
use crate::launch::authlib::AuthlibInjectorSpec;
use crate::launch::sanitizer::LogSanitizer;
use crate::minecraft::{
    LibraryKind, OsName, RuleContext, VersionMetadata, VersionType, resolve_libraries,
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
    validate_version_id(&ver.id)?;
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
    if inst.window_width > 0 && inst.window_height > 0 {
        ctx.features
            .insert("has_custom_resolution".to_owned(), true);
    }

    let libraries_dir = options.mc_root.join("libraries");
    let cp_sep = match ctx.os_name {
        OsName::Windows => ";",
        OsName::Osx | OsName::Linux => ":",
    };
    let classpath = build_classpath(options, &ctx, &libraries_dir, cp_sep)?;
    let vars = build_placeholders(options, &libraries_dir, &classpath, cp_sep, access_token);

    let mut raw_jvm: Vec<String> = auth
        .authlib_injector
        .as_ref()
        .map(AuthlibInjectorSpec::to_jvm_args)
        .unwrap_or_default();
    raw_jvm.push(format!("-Xms{}m", inst.min_memory_mb));
    raw_jvm.push(format!("-Xmx{}m", inst.max_memory_mb));
    raw_jvm.extend(inst.custom_jvm_args.iter().cloned());

    let version_jvm = ver.resolved_jvm_arguments(&ctx);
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

    let mut args: Vec<String> = raw_jvm.iter().map(|a| expand_template(a, &vars)).collect();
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

/// 校验版本 ID 为单一安全路径段，防止路径穿越或分隔符注入。
fn validate_version_id(version_id: &str) -> Result<()> {
    if version_id.is_empty()
        || version_id.contains("..")
        || version_id.contains('/')
        || version_id.contains('\\')
        || version_id.contains('\0')
    {
        return Err(CoreError::InvalidMetadata {
            detail: format!("unsafe version id: '{version_id}'"),
        });
    }
    let mut components = Path::new(version_id).components();
    match (components.next(), components.next()) {
        (Some(Component::Normal(_)), None) => Ok(()),
        _ => Err(CoreError::InvalidMetadata {
            detail: format!("version id must be a single normal path segment: '{version_id}'"),
        }),
    }
}

/// 按账号类型解析并校验访问令牌：在线账号严禁为空或纯空白，离线账号允许回退为 `"0"`。
fn resolve_access_token(auth: &LaunchAuthContext) -> Result<&str> {
    let token = auth
        .access_token
        .as_ref()
        .map(SecretToken::expose_secret)
        .filter(|t| !t.trim().is_empty());

    match (&auth.account.kind, token) {
        (_, Some(valid)) => Ok(valid),
        (AccountKind::Offline, None) => Ok("0"),
        (AccountKind::Microsoft | AccountKind::Yggdrasil { .. }, None) => {
            Err(CoreError::InvalidConfig {
                detail: "online account requires a non-empty access_token".to_owned(),
            })
        }
    }
}

/// 收集去重保序的 Classpath 依赖库并在末尾追加客户端主 JAR，按平台分隔符拼接。
fn build_classpath(
    options: &LaunchOptions,
    ctx: &RuleContext,
    libraries_dir: &Path,
    sep: &str,
) -> Result<String> {
    let resolved = resolve_libraries(&options.version.libraries, ctx, libraries_dir)?;
    let (mut seen, mut entries) = (BTreeSet::new(), Vec::new());
    let mut push_unique = |path: &Path| {
        let s = path.to_string_lossy().into_owned();
        if seen.insert(s.clone()) {
            entries.push(s);
        }
    };
    for lib in resolved.iter().filter(|l| l.kind == LibraryKind::Classpath) {
        push_unique(&lib.local_path);
    }
    let id = &options.version.id;
    let client_jar = options.mc_root.join("versions").join(id);
    push_unique(&client_jar.join(format!("{id}.jar")));
    Ok(entries.join(sep))
}

/// 构造 `${key}` 模板变量映射表。
fn build_placeholders<'a>(
    options: &LaunchOptions,
    libraries_dir: &Path,
    classpath: &str,
    cp_sep: &str,
    access_token: &str,
) -> BTreeMap<&'a str, String> {
    let p = |path: &Path| path.to_string_lossy().into_owned();
    let (inst, acc, ver) = (&options.instance, &options.auth.account, &options.version);
    let assets_dir = p(&options.mc_root.join("assets"));
    let assets_index = ver
        .assets
        .clone()
        .or_else(|| ver.asset_index.as_ref().map(|i| i.id.clone()))
        .unwrap_or_else(|| "legacy".to_owned());
    let user_type = match acc.kind {
        AccountKind::Microsoft => "msa",
        AccountKind::Yggdrasil { .. } => "mojang",
        AccountKind::Offline => "legacy",
    };
    let version_type = match ver.version_type {
        Some(VersionType::Release) | Some(VersionType::Unknown) | None => "release",
        Some(VersionType::Snapshot) => "snapshot",
        Some(VersionType::OldBeta) => "old_beta",
        Some(VersionType::OldAlpha) => "old_alpha",
    };
    BTreeMap::from([
        ("natives_directory", p(&options.natives_dir)),
        ("launcher_name", options.launcher_name.clone()),
        ("launcher_version", options.launcher_version.clone()),
        ("classpath", classpath.to_owned()),
        ("classpath_separator", cp_sep.to_owned()),
        ("library_directory", p(libraries_dir)),
        ("auth_player_name", acc.username.clone()),
        ("version_name", ver.id.clone()),
        ("game_directory", p(&inst.game_dir)),
        ("assets_root", assets_dir.clone()),
        ("game_assets", assets_dir),
        ("assets_index_name", assets_index),
        ("auth_uuid", acc.profile_uuid.simple().to_string()),
        ("auth_access_token", access_token.to_owned()),
        ("user_type", user_type.to_owned()),
        ("version_type", version_type.to_owned()),
        ("user_properties", "{}".to_owned()),
        ("clientid", String::new()),
        ("auth_xuid", String::new()),
        ("resolution_width", inst.window_width.to_string()),
        ("resolution_height", inst.window_height.to_string()),
    ])
}

/// 单遍扫描替换 `${key}` 占位符，避免替换值自身引发二次展开。
fn expand_template(template: &str, vars: &BTreeMap<&str, String>) -> String {
    let mut output = String::with_capacity(template.len());
    let mut rest = template;
    while let Some(start) = rest.find("${") {
        output.push_str(&rest[..start]);
        let after = &rest[start + 2..];
        let Some(end) = after.find('}') else {
            output.push_str(&rest[start..]);
            return output;
        };
        match vars.get(&after[..end]) {
            Some(val) => output.push_str(val),
            None => output.push_str(&rest[start..start + 2 + end + 1]),
        }
        rest = &after[end + 1..];
    }
    output.push_str(rest);
    output
}

/// 对包含空白、引号或为空的命令行片段添加双引号转义。
fn quote_cli_arg(arg: &str) -> String {
    if arg.is_empty() || arg.chars().any(|c| c.is_whitespace() || c == '"') {
        format!("\"{}\"", arg.replace('"', "\\\""))
    } else {
        arg.to_owned()
    }
}

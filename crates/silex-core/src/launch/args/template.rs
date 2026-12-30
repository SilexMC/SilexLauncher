//! 启动参数模板占位符、Classpath 构建、路径安全校验与命令行转义工具。

use std::borrow::Cow;
use std::collections::{BTreeMap, HashSet};
use std::path::{Component, Path};

use mc_authkit::SecretToken;

use crate::auth::AccountKind;
use crate::config::validate_safe_id;
use crate::error::{CoreError, Result};
use crate::minecraft::{RuleContext, VersionType, resolve_libraries};

use super::builder::{LaunchAuthContext, LaunchOptions};

/// 校验版本 ID 为单一安全路径段，防止路径穿越、分隔符注入或 Windows 保留名。
pub(super) fn validate_version_id(version_id: &str) -> Result<()> {
    validate_safe_id("version id", version_id).map_err(|err| match err {
        CoreError::InvalidConfig { detail } => CoreError::InvalidMetadata { detail },
        other => other,
    })
}

/// 校验单人存档目录名为单个安全路径段，拒绝空值、空白、控制字符与路径穿越。
pub(super) fn validate_world_folder(folder: &str) -> Result<()> {
    if folder.trim().is_empty()
        || folder.chars().any(char::is_control)
        || folder.contains("..")
        || folder.contains('/')
        || folder.contains('\\')
        || folder.contains('\0')
    {
        return Err(CoreError::InvalidConfig {
            detail: format!("unsafe quick play world folder: '{folder}'"),
        });
    }
    let mut components = Path::new(folder).components();
    match (components.next(), components.next()) {
        (Some(Component::Normal(_)), None) => Ok(()),
        _ => Err(CoreError::InvalidConfig {
            detail: format!("world folder must be a single normal path segment: '{folder}'"),
        }),
    }
}

/// 按账号类型解析并校验访问令牌：在线账号严禁为空或纯空白，离线账号允许回退为 `"0"`。
pub(super) fn resolve_access_token(auth: &LaunchAuthContext) -> Result<&str> {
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
pub(super) fn build_classpath(
    options: &LaunchOptions,
    ctx: &RuleContext,
    libraries_dir: &Path,
    sep: &str,
) -> Result<String> {
    let resolved = resolve_libraries(&options.version.libraries, ctx, libraries_dir)?;
    let mut seen = HashSet::new();
    let mut out = String::new();
    let mut push_unique = |path: &Path| {
        let s = path.to_string_lossy();
        if !seen.contains(s.as_ref()) {
            if !out.is_empty() {
                out.push_str(sep);
            }
            out.push_str(&s);
            seen.insert(s.into_owned());
        }
    };
    for lib in resolved.iter().filter(|l| l.on_classpath) {
        push_unique(&lib.local_path);
    }
    let jar_id = options.version.effective_jar_id();
    let client_jar = options.mc_root.join("versions").join(jar_id);
    push_unique(&client_jar.join(format!("{jar_id}.jar")));
    Ok(out)
}

/// 构造 `${key}` 模板变量映射表（优先借用，避免无谓堆分配）。
pub(super) fn build_placeholders<'a>(
    options: &'a LaunchOptions,
    libraries_dir: &'a Path,
    assets_dir: &'a Path,
    classpath: &'a str,
    cp_sep: &'a str,
    access_token: &'a str,
) -> BTreeMap<&'static str, Cow<'a, str>> {
    let (inst, acc, ver) = (&options.instance, &options.auth.account, &options.version);
    let assets_index = ver
        .assets
        .as_deref()
        .or_else(|| ver.asset_index.as_ref().map(|i| i.id.as_str()))
        .unwrap_or("legacy");
    let user_type = match acc.kind {
        AccountKind::Microsoft => "msa",
        AccountKind::Yggdrasil { .. } => "mojang",
        AccountKind::Offline => "legacy",
    };
    let default_version_type = match ver.version_type {
        Some(VersionType::Release) | Some(VersionType::Unknown) | None => "release",
        Some(VersionType::Snapshot) => "snapshot",
        Some(VersionType::OldBeta) => "old_beta",
        Some(VersionType::OldAlpha) => "old_alpha",
    };
    let version_type = options
        .custom_version_type
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(default_version_type);
    let mut vars = BTreeMap::from([
        ("natives_directory", options.natives_dir.to_string_lossy()),
        (
            "launcher_name",
            Cow::Borrowed(options.launcher_name.as_str()),
        ),
        (
            "launcher_version",
            Cow::Borrowed(options.launcher_version.as_str()),
        ),
        ("classpath", Cow::Borrowed(classpath)),
        ("classpath_separator", Cow::Borrowed(cp_sep)),
        ("library_directory", libraries_dir.to_string_lossy()),
        ("auth_player_name", Cow::Borrowed(acc.username.as_str())),
        ("version_name", Cow::Borrowed(ver.id.as_str())),
        ("game_directory", inst.game_dir.to_string_lossy()),
        ("assets_root", assets_dir.to_string_lossy()),
        ("game_assets", assets_dir.to_string_lossy()),
        ("assets_index_name", Cow::Borrowed(assets_index)),
        (
            "auth_uuid",
            Cow::Owned(acc.profile_uuid.simple().to_string()),
        ),
        ("auth_access_token", Cow::Borrowed(access_token)),
        ("user_type", Cow::Borrowed(user_type)),
        ("version_type", Cow::Borrowed(version_type)),
        ("user_properties", Cow::Borrowed("{}")),
        ("clientid", Cow::Borrowed("")),
        ("auth_xuid", Cow::Borrowed("")),
        (
            "resolution_width",
            Cow::Owned(inst.window_width.to_string()),
        ),
        (
            "resolution_height",
            Cow::Owned(inst.window_height.to_string()),
        ),
    ]);
    if let Some(world_folder) = options.quick_play_singleplayer.as_deref() {
        vars.insert("quickPlaySingleplayer", Cow::Borrowed(world_folder));
    }
    vars
}

/// 单遍扫描替换 `${key}` 占位符，避免替换值自身引发二次展开。
pub(super) fn expand_template(template: &str, vars: &BTreeMap<&str, Cow<'_, str>>) -> String {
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
pub(super) fn quote_cli_arg(arg: &str) -> String {
    if arg.is_empty() || arg.chars().any(|c| c.is_whitespace() || c == '"') {
        format!("\"{}\"", arg.replace('"', "\\\""))
    } else {
        arg.to_owned()
    }
}

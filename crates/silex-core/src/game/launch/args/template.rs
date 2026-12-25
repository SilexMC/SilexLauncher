//! 启动参数模板占位符、Classpath 构建、路径安全校验与命令行转义工具。

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Component, Path};

use mc_authkit::SecretToken;

use crate::auth::AccountKind;
use crate::error::{CoreError, Result};
use crate::minecraft::{LibraryKind, RuleContext, VersionType, resolve_libraries};

use super::{LaunchAuthContext, LaunchOptions};

/// 校验版本 ID 为单一安全路径段，防止路径穿越或分隔符注入。
pub(super) fn validate_version_id(version_id: &str) -> Result<()> {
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
    let jar_id = options.version.effective_jar_id();
    let client_jar = options.mc_root.join("versions").join(jar_id);
    push_unique(&client_jar.join(format!("{jar_id}.jar")));
    Ok(entries.join(sep))
}

/// 构造 `${key}` 模板变量映射表。
pub(super) fn build_placeholders<'a>(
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
    let mut vars = BTreeMap::from([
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
    ]);
    if let Some(world_folder) = &options.quick_play_singleplayer {
        vars.insert("quickPlaySingleplayer", world_folder.clone());
    }
    vars
}

/// 单遍扫描替换 `${key}` 占位符，避免替换值自身引发二次展开。
pub(super) fn expand_template(template: &str, vars: &BTreeMap<&str, String>) -> String {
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

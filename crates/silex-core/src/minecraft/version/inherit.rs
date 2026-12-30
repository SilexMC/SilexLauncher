//! Minecraft `version.json` `inheritsFrom` 多层继承链解析与合并引擎。

use std::borrow::Cow;
use std::collections::{BTreeMap, HashSet};
use std::path::Path;

use crate::error::{CoreError, Result};
use crate::minecraft::deps::maven::MavenCoordinate;
use crate::minecraft::rules::{Rule, RuleAction, RuleOs};
use crate::minecraft::version::model::{
    ArgumentEntry, Library, VersionArguments, VersionDownloads, VersionMetadata,
};

/// 允许的最大版本继承链深度（防止恶意或损坏元数据导致无限递归）。
pub const MAX_INHERITANCE_DEPTH: usize = 8;

/// 将子版本元数据合并到父版本元数据上，返回 `inherits_from == None` 的拍平元数据。
pub fn merge_version_metadata(
    parent: &VersionMetadata,
    child: &VersionMetadata,
) -> Result<VersionMetadata> {
    merge_version_metadata_owned(parent.clone(), child.clone())
}

/// 消费父子版本元数据所有权并执行零克隆合并，返回 `inherits_from == None` 的拍平元数据。
fn merge_version_metadata_owned(
    parent: VersionMetadata,
    child: VersionMetadata,
) -> Result<VersionMetadata> {
    let main_class = if !child.main_class.trim().is_empty() {
        child.main_class
    } else if !parent.main_class.trim().is_empty() {
        parent.main_class
    } else {
        return Err(CoreError::InvalidMetadata {
            detail: format!(
                "merged version '{}' is missing mainClass (parent '{}')",
                child.id, parent.id
            ),
        });
    };

    let jar = if child.jar.as_deref().is_some_and(|j| !j.trim().is_empty()) {
        child.jar
    } else if child
        .downloads
        .as_ref()
        .and_then(|d| d.client.as_ref())
        .is_some()
    {
        Some(child.id.clone())
    } else if parent.jar.as_deref().is_some_and(|j| !j.trim().is_empty()) {
        parent.jar
    } else {
        Some(parent.id)
    };

    let (arguments, minecraft_arguments) = merge_arguments_owned(
        parent.arguments,
        parent.minecraft_arguments,
        child.arguments,
        child.minecraft_arguments,
    );
    let libraries = merge_libraries_owned(parent.libraries, child.libraries)?;
    let downloads = merge_downloads_owned(parent.downloads, child.downloads);

    Ok(VersionMetadata {
        id: child.id,
        inherits_from: None,
        jar,
        version_type: child.version_type.or(parent.version_type),
        main_class,
        minecraft_arguments,
        arguments,
        asset_index: child.asset_index.or(parent.asset_index),
        assets: child.assets.or(parent.assets),
        downloads,
        java_version: child.java_version.or(parent.java_version),
        libraries,
        compliance_level: child.compliance_level.or(parent.compliance_level),
        time: child.time.or(parent.time),
        release_time: child.release_time.or(parent.release_time),
    })
}

/// 从给定根版本元数据出发，通过自定义父版本加载回调逐层拍平 `inheritsFrom` 继承链。
///
/// 内置循环引用检测、深度上限保护（[`MAX_INHERITANCE_DEPTH`]）与父版本 ID 路径安全校验。
pub fn resolve_version_with_loader<F>(
    root: &VersionMetadata,
    load_parent: F,
) -> Result<VersionMetadata>
where
    F: FnMut(&str) -> Result<VersionMetadata>,
{
    resolve_version_owned(root.clone(), load_parent)
}

/// 消费根版本元数据并按继承链自顶向下无克隆合并。
fn resolve_version_owned<F>(
    mut root: VersionMetadata,
    mut load_parent: F,
) -> Result<VersionMetadata>
where
    F: FnMut(&str) -> Result<VersionMetadata>,
{
    validate_inherit_version_id(&root.id)?;
    let mut visited = HashSet::new();
    visited.insert(root.id.clone());

    let mut current_parent = root.inherits_from.take();
    let mut chain = vec![root];

    while let Some(parent_id) = current_parent {
        validate_inherit_version_id(&parent_id)?;
        if chain.len() >= MAX_INHERITANCE_DEPTH {
            return Err(CoreError::InvalidMetadata {
                detail: format!(
                    "version inheritance depth exceeded maximum ({MAX_INHERITANCE_DEPTH}) at '{parent_id}'"
                ),
            });
        }
        if visited.contains(&parent_id) {
            return Err(CoreError::InvalidMetadata {
                detail: format!("cyclic version inheritance detected at '{parent_id}'"),
            });
        }

        let mut parent_meta = load_parent(&parent_id)?;
        visited.insert(parent_id);
        current_parent = parent_meta.inherits_from.take();
        chain.push(parent_meta);
    }

    let mut merged = match chain.pop() {
        Some(base) => base,
        None => {
            return Err(CoreError::InvalidMetadata {
                detail: "version inheritance chain is unexpectedly empty".to_owned(),
            });
        }
    };

    while let Some(child) = chain.pop() {
        merged = merge_version_metadata_owned(merged, child)?;
    }
    merged.inherits_from = None;
    Ok(merged)
}

/// 从 `<versions_dir>/<version_id>/<version_id>.json` 读取并递归拍平整个继承链。
pub fn resolve_version_metadata(versions_dir: &Path, version_id: &str) -> Result<VersionMetadata> {
    validate_inherit_version_id(version_id)?;
    let root_path = versions_dir
        .join(version_id)
        .join(format!("{version_id}.json"));
    let root_meta = VersionMetadata::load_from_file(&root_path)?;

    resolve_version_owned(root_meta, |parent_id| {
        validate_inherit_version_id(parent_id)?;
        let parent_path = versions_dir
            .join(parent_id)
            .join(format!("{parent_id}.json"));
        VersionMetadata::load_from_file(&parent_path)
    })
}

/// 合并父子版本的 `arguments` 与老版 `minecraftArguments`。
fn merge_arguments_owned(
    parent_args: Option<VersionArguments>,
    parent_legacy: Option<String>,
    child_args: Option<VersionArguments>,
    child_legacy: Option<String>,
) -> (Option<VersionArguments>, Option<String>) {
    if parent_args.is_some() || child_args.is_some() {
        let mut game = Vec::new();
        let mut jvm = Vec::new();

        if let Some(p_args) = parent_args {
            game.extend(p_args.game);
            jvm.extend(p_args.jvm);
        } else if let Some(legacy) = parent_legacy {
            game.extend(
                legacy
                    .split_whitespace()
                    .map(|part| ArgumentEntry::Simple(part.to_owned())),
            );
        }

        if let Some(c_args) = child_args {
            game.extend(c_args.game);
            jvm.extend(c_args.jvm);
        } else if let Some(legacy) = child_legacy {
            game.extend(
                legacy
                    .split_whitespace()
                    .map(|part| ArgumentEntry::Simple(part.to_owned())),
            );
        }

        return (Some(VersionArguments { game, jvm }), None);
    }

    (None, child_legacy.or(parent_legacy))
}

/// 合并父子依赖库：子库置前，并按 `(group:artifact[:classifier], has_legacy_natives)` 覆盖父库。
///
/// 若子库无条件（`rules` 为空）则覆盖父库中所有同键条目；若子库带 `rules`，
/// 仅覆盖父库中同键且规整化规则集合等价的条目，保留其他平台规则库。
fn merge_libraries_owned(
    parent_libs: Vec<Library>,
    child_libs: Vec<Library>,
) -> Result<Vec<Library>> {
    struct OverridePolicy<'a> {
        unconditional: bool,
        rule_sets: Vec<Vec<CanonicalRule<'a>>>,
    }

    let kept_parent = {
        let mut overrides: BTreeMap<(String, bool), OverridePolicy<'_>> = BTreeMap::new();

        for lib in &child_libs {
            let key = (
                MavenCoordinate::parse(&lib.name)?.override_key(),
                !lib.natives.is_empty(),
            );
            let policy = overrides.entry(key).or_insert(OverridePolicy {
                unconditional: false,
                rule_sets: Vec::new(),
            });
            if lib.rules.is_empty() {
                policy.unconditional = true;
            } else {
                policy.rule_sets.push(canonicalize_rules(&lib.rules));
            }
        }

        let mut kept = Vec::with_capacity(parent_libs.len());
        for lib in parent_libs {
            let key = (
                MavenCoordinate::parse(&lib.name)?.override_key(),
                !lib.natives.is_empty(),
            );
            let parent_rules = canonicalize_rules(&lib.rules);
            let shadowed = overrides.get(&key).is_some_and(|policy| {
                policy.unconditional || policy.rule_sets.iter().any(|rules| rules == &parent_rules)
            });
            if !shadowed {
                kept.push(lib);
            }
        }
        kept
    };

    let mut merged = child_libs;
    merged.reserve(kept_parent.len());
    merged.extend(kept_parent);
    Ok(merged)
}

#[derive(Debug, PartialEq, Eq, PartialOrd, Ord)]
struct CanonicalRuleOs<'a> {
    name: Option<Cow<'a, str>>,
    version: Option<&'a str>,
    arch: Option<Cow<'a, str>>,
}

#[derive(Debug, PartialEq, Eq, PartialOrd, Ord)]
struct CanonicalRule<'a> {
    action: u8,
    os: Option<CanonicalRuleOs<'a>>,
    features: &'a BTreeMap<String, bool>,
}

fn canonicalize_rules(rules: &[Rule]) -> Vec<CanonicalRule<'_>> {
    let mut out: Vec<CanonicalRule<'_>> = rules
        .iter()
        .map(|rule| CanonicalRule {
            action: match rule.action {
                RuleAction::Allow => 0,
                RuleAction::Disallow => 1,
            },
            os: rule.os.as_ref().and_then(canonicalize_rule_os),
            features: &rule.features,
        })
        .collect();
    out.sort();
    out
}

fn canonicalize_rule_os(os: &RuleOs) -> Option<CanonicalRuleOs<'_>> {
    let name = os.name.as_deref().map(|raw| {
        if raw.eq_ignore_ascii_case("macos") {
            Cow::Borrowed("osx")
        } else if raw.bytes().all(|b| !b.is_ascii_uppercase()) {
            Cow::Borrowed(raw)
        } else {
            Cow::Owned(raw.to_ascii_lowercase())
        }
    });
    let arch = os.arch.as_deref().map(|raw| {
        if raw.eq_ignore_ascii_case("i386") || raw.eq_ignore_ascii_case("i686") {
            Cow::Borrowed("x86")
        } else if raw.eq_ignore_ascii_case("x86_64") || raw.eq_ignore_ascii_case("amd64") {
            Cow::Borrowed("x64")
        } else if raw.eq_ignore_ascii_case("aarch64") {
            Cow::Borrowed("arm64")
        } else if raw.bytes().all(|b| !b.is_ascii_uppercase()) {
            Cow::Borrowed(raw)
        } else {
            Cow::Owned(raw.to_ascii_lowercase())
        }
    });
    let version = os.version.as_deref();
    if name.is_none() && arch.is_none() && version.is_none() {
        None
    } else {
        Some(CanonicalRuleOs {
            name,
            version,
            arch,
        })
    }
}

/// 逐字段合并 `downloads` 工件信息（子非空覆盖父）。
fn merge_downloads_owned(
    parent: Option<VersionDownloads>,
    child: Option<VersionDownloads>,
) -> Option<VersionDownloads> {
    let (p_client, p_cm, p_server, p_sm) = match parent {
        Some(d) => (d.client, d.client_mappings, d.server, d.server_mappings),
        None => (None, None, None, None),
    };
    let (c_client, c_cm, c_server, c_sm) = match child {
        Some(d) => (d.client, d.client_mappings, d.server, d.server_mappings),
        None => (None, None, None, None),
    };

    let merged = VersionDownloads {
        client: c_client.or(p_client),
        client_mappings: c_cm.or(p_cm),
        server: c_server.or(p_server),
        server_mappings: c_sm.or(p_sm),
    };

    if merged.client.is_none()
        && merged.client_mappings.is_none()
        && merged.server.is_none()
        && merged.server_mappings.is_none()
    {
        None
    } else {
        Some(merged)
    }
}

/// 校验继承链中的版本 ID 为跨平台安全单段路径（映射为 [`CoreError::InvalidMetadata`]）。
fn validate_inherit_version_id(version_id: &str) -> Result<()> {
    crate::config::validate_safe_id("inherited version id", version_id).map_err(|err| match err {
        CoreError::InvalidConfig { detail } => CoreError::InvalidMetadata { detail },
        other => other,
    })
}

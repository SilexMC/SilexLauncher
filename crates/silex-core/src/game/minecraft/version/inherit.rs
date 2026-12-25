//! Minecraft `version.json` `inheritsFrom` 多层继承链解析与合并引擎。

use std::collections::{BTreeMap, HashSet};
use std::path::Path;

use crate::error::{CoreError, Result};
use crate::game::minecraft::maven::MavenCoordinate;
use crate::game::minecraft::rules::{Rule, RuleAction, RuleOs};
use crate::game::minecraft::version::model::{
    ArgumentEntry, Library, VersionArguments, VersionDownloads, VersionMetadata,
};

/// 允许的最大版本继承链深度（防止恶意或损坏元数据导致无限递归）。
pub const MAX_INHERITANCE_DEPTH: usize = 8;

/// 将子版本元数据合并到父版本元数据上，返回 `inherits_from == None` 的拍平元数据。
pub fn merge_version_metadata(
    parent: &VersionMetadata,
    child: &VersionMetadata,
) -> Result<VersionMetadata> {
    let main_class = if !child.main_class.trim().is_empty() {
        child.main_class.clone()
    } else if !parent.main_class.trim().is_empty() {
        parent.main_class.clone()
    } else {
        return Err(CoreError::InvalidMetadata {
            detail: format!(
                "merged version '{}' is missing mainClass (parent '{}')",
                child.id, parent.id
            ),
        });
    };

    let jar = if let Some(explicit_jar) = child.jar.as_deref().filter(|j| !j.trim().is_empty()) {
        Some(explicit_jar.to_owned())
    } else if child
        .downloads
        .as_ref()
        .and_then(|d| d.client.as_ref())
        .is_some()
    {
        Some(child.id.clone())
    } else {
        Some(parent.effective_jar_id().to_owned())
    };

    let (arguments, minecraft_arguments) = merge_arguments(parent, child);
    let libraries = merge_libraries(&parent.libraries, &child.libraries)?;
    let downloads = merge_downloads(parent.downloads.as_ref(), child.downloads.as_ref());

    Ok(VersionMetadata {
        id: child.id.clone(),
        inherits_from: None,
        jar,
        version_type: child.version_type.or(parent.version_type),
        main_class,
        minecraft_arguments,
        arguments,
        asset_index: child
            .asset_index
            .clone()
            .or_else(|| parent.asset_index.clone()),
        assets: child.assets.clone().or_else(|| parent.assets.clone()),
        downloads,
        java_version: child
            .java_version
            .clone()
            .or_else(|| parent.java_version.clone()),
        libraries,
        compliance_level: child.compliance_level.or(parent.compliance_level),
        time: child.time.clone().or_else(|| parent.time.clone()),
        release_time: child
            .release_time
            .clone()
            .or_else(|| parent.release_time.clone()),
    })
}

/// 从给定根版本元数据出发，通过自定义父版本加载回调逐层拍平 `inheritsFrom` 继承链。
///
/// 内置循环引用检测、深度上限保护（[`MAX_INHERITANCE_DEPTH`]）与父版本 ID 路径安全校验。
pub fn resolve_version_with_loader<F>(
    root: &VersionMetadata,
    mut load_parent: F,
) -> Result<VersionMetadata>
where
    F: FnMut(&str) -> Result<VersionMetadata>,
{
    validate_inherit_version_id(&root.id)?;
    let mut visited = HashSet::new();
    visited.insert(root.id.clone());

    let mut chain = vec![root.clone()];
    let mut current_parent = root.inherits_from.clone();

    while let Some(parent_id) = current_parent {
        validate_inherit_version_id(&parent_id)?;
        if chain.len() >= MAX_INHERITANCE_DEPTH {
            return Err(CoreError::InvalidMetadata {
                detail: format!(
                    "version inheritance depth exceeded maximum ({MAX_INHERITANCE_DEPTH}) at '{parent_id}'"
                ),
            });
        }
        if !visited.insert(parent_id.clone()) {
            return Err(CoreError::InvalidMetadata {
                detail: format!("cyclic version inheritance detected at '{parent_id}'"),
            });
        }

        let parent_meta = load_parent(&parent_id)?;
        current_parent = parent_meta.inherits_from.clone();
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
        merged = merge_version_metadata(&merged, &child)?;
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

    resolve_version_with_loader(&root_meta, |parent_id| {
        validate_inherit_version_id(parent_id)?;
        let parent_path = versions_dir
            .join(parent_id)
            .join(format!("{parent_id}.json"));
        VersionMetadata::load_from_file(&parent_path)
    })
}

/// 合并父子版本的 `arguments` 与老版 `minecraftArguments`。
fn merge_arguments(
    parent: &VersionMetadata,
    child: &VersionMetadata,
) -> (Option<VersionArguments>, Option<String>) {
    if parent.arguments.is_some() || child.arguments.is_some() {
        let mut game = Vec::new();
        let mut jvm = Vec::new();

        if let Some(parent_args) = &parent.arguments {
            game.extend(parent_args.game.iter().cloned());
            jvm.extend(parent_args.jvm.iter().cloned());
        } else if let Some(legacy) = &parent.minecraft_arguments {
            game.extend(
                legacy
                    .split_whitespace()
                    .map(|part| ArgumentEntry::Simple(part.to_owned())),
            );
        }

        if let Some(child_args) = &child.arguments {
            game.extend(child_args.game.iter().cloned());
            jvm.extend(child_args.jvm.iter().cloned());
        } else if let Some(legacy) = &child.minecraft_arguments {
            game.extend(
                legacy
                    .split_whitespace()
                    .map(|part| ArgumentEntry::Simple(part.to_owned())),
            );
        }

        return (Some(VersionArguments { game, jvm }), None);
    }

    let legacy = child
        .minecraft_arguments
        .clone()
        .or_else(|| parent.minecraft_arguments.clone());
    (None, legacy)
}

/// 合并父子依赖库：子库置前，并按 `(group:artifact[:classifier], has_legacy_natives)` 覆盖父库。
///
/// 若子库无条件（`rules` 为空）则覆盖父库中所有同键条目；若子库带 `rules`，
/// 仅覆盖父库中同键且规整化规则集合等价的条目，保留其他平台规则库。
fn merge_libraries(parent_libs: &[Library], child_libs: &[Library]) -> Result<Vec<Library>> {
    struct OverridePolicy {
        unconditional: bool,
        rule_sets: Vec<Vec<CanonicalRule>>,
    }

    let mut overrides: BTreeMap<(String, bool), OverridePolicy> = BTreeMap::new();
    let mut merged = Vec::with_capacity(child_libs.len() + parent_libs.len());

    for lib in child_libs {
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
        merged.push(lib.clone());
    }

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
            merged.push(lib.clone());
        }
    }

    Ok(merged)
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct CanonicalRuleOs {
    name: Option<String>,
    version: Option<String>,
    arch: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct CanonicalRule {
    action: u8,
    os: Option<CanonicalRuleOs>,
    features: BTreeMap<String, bool>,
}

fn canonicalize_rules(rules: &[Rule]) -> Vec<CanonicalRule> {
    let mut out: Vec<CanonicalRule> = rules
        .iter()
        .map(|rule| CanonicalRule {
            action: match rule.action {
                RuleAction::Allow => 0,
                RuleAction::Disallow => 1,
            },
            os: rule.os.as_ref().and_then(canonicalize_rule_os),
            features: rule.features.clone(),
        })
        .collect();
    out.sort();
    out
}

fn canonicalize_rule_os(os: &RuleOs) -> Option<CanonicalRuleOs> {
    let name = os.name.as_deref().map(|raw| {
        let lower = raw.to_ascii_lowercase();
        if lower == "macos" {
            "osx".to_owned()
        } else {
            lower
        }
    });
    let arch = os.arch.as_deref().map(|raw| {
        let lower = raw.to_ascii_lowercase();
        match lower.as_str() {
            "i386" | "i686" => "x86".to_owned(),
            "x86_64" | "amd64" => "x64".to_owned(),
            "aarch64" => "arm64".to_owned(),
            _ => lower,
        }
    });
    let version = os.version.clone();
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
fn merge_downloads(
    parent: Option<&VersionDownloads>,
    child: Option<&VersionDownloads>,
) -> Option<VersionDownloads> {
    let merged = VersionDownloads {
        client: child
            .and_then(|d| d.client.clone())
            .or_else(|| parent.and_then(|d| d.client.clone())),
        client_mappings: child
            .and_then(|d| d.client_mappings.clone())
            .or_else(|| parent.and_then(|d| d.client_mappings.clone())),
        server: child
            .and_then(|d| d.server.clone())
            .or_else(|| parent.and_then(|d| d.server.clone())),
        server_mappings: child
            .and_then(|d| d.server_mappings.clone())
            .or_else(|| parent.and_then(|d| d.server_mappings.clone())),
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
    crate::platform::config::validate_safe_id("inherited version id", version_id).map_err(|err| {
        match err {
            CoreError::InvalidConfig { detail } => CoreError::InvalidMetadata { detail },
            other => other,
        }
    })
}

//! NeoForge 安装器阶段辅助函数（前置校验、元数据落盘与实例绑定）。

use std::path::{Path, PathBuf};

use crate::error::{CoreError, Result};
use crate::game::loader::neoforge::NeoForgeInstallOptions;
use crate::game::loader::neoforge::types::BROKEN_LEGACY_VERSION;
use crate::game::loader::{validate_safe_id, write_text_atomic};
use crate::instance::{InstanceManager, InstanceRecord, LoaderKind, LoaderSpec};
use crate::minecraft::VersionMetadata;

/// 校验 NeoForge 安装输入参数、屏蔽已知损坏版本并确认父原版 JAR 存在。
pub(super) fn validate_and_locate_parent_jar(
    mc_version: &str,
    neoforge_version: &str,
    options: &NeoForgeInstallOptions,
) -> Result<PathBuf> {
    validate_safe_id("minecraft version", mc_version)?;
    validate_safe_id("neoforge version", neoforge_version)?;
    if mc_version == "1.20.1"
        && neoforge_version
            .strip_prefix("1.20.1-")
            .unwrap_or(neoforge_version)
            == BROKEN_LEGACY_VERSION
    {
        return Err(CoreError::InvalidConfig {
            detail: format!(
                "neoforge legacy version '{BROKEN_LEGACY_VERSION}' is known broken and unavailable"
            ),
        });
    }
    if let Some(custom_id) = &options.custom_version_id {
        validate_safe_id("custom neoforge version id", custom_id)?;
    }

    let jar = options
        .shared_dir
        .join("versions")
        .join(mc_version)
        .join(format!("{mc_version}.jar"));
    if !jar.is_file() {
        return Err(CoreError::InvalidMetadata {
            detail: format!("parent minecraft client jar not found: {}", jar.display()),
        });
    }
    Ok(jar)
}

/// 原子写入 NeoForge 版本元数据 JSON 并可选绑定至目标独立实例。
pub(super) fn finalize_neoforge_metadata(
    mut version_meta: VersionMetadata,
    mc_version: &str,
    neoforge_version: &str,
    options: &NeoForgeInstallOptions,
) -> Result<(String, PathBuf, Option<InstanceRecord>)> {
    let version_id = match &options.custom_version_id {
        Some(custom) => custom.clone(),
        None => {
            validate_safe_id("neoforge version id", &version_meta.id)?;
            version_meta.id.clone()
        }
    };
    version_meta.id = version_id.clone();
    if version_meta
        .inherits_from
        .as_deref()
        .is_none_or(|p| p.trim().is_empty())
    {
        version_meta.inherits_from = Some(mc_version.to_owned());
    } else if let Some(parent) = version_meta.inherits_from.as_deref() {
        validate_safe_id("neoforge inheritsFrom", parent)?;
    }

    let version_json_path: PathBuf = Path::new(&options.shared_dir)
        .join("versions")
        .join(&version_id)
        .join(format!("{version_id}.json"));
    let serialized =
        serde_json::to_string_pretty(&version_meta).map_err(|err| CoreError::InvalidMetadata {
            detail: format!("failed to serialize neoforge version metadata: {err}"),
        })?;
    write_text_atomic(&version_json_path, &serialized)?;

    let instance = match &options.bind_instance {
        Some(binding) => {
            let manager = InstanceManager::new(binding.layout.clone());
            let spec = LoaderSpec::new(LoaderKind::NeoForge, neoforge_version)
                .with_version_id(&version_id);
            Some(manager.update_loader(&binding.instance_id, spec)?)
        }
        None => None,
    };

    Ok((version_id, version_json_path, instance))
}

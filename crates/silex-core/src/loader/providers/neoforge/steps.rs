//! NeoForge 安装器前置校验辅助函数。

use std::path::PathBuf;

use crate::error::{CoreError, Result};
use crate::loader::common::ensure_parent_minecraft_jar;
use crate::loader::providers::neoforge::NeoForgeInstallOptions;
use crate::loader::providers::neoforge::types::BROKEN_LEGACY_VERSION;
use crate::loader::validate_safe_id;

/// 校验 NeoForge 安装输入参数、屏蔽已知损坏版本并异步确认父原版 JAR 存在。
pub(super) async fn validate_and_locate_parent_jar(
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

    ensure_parent_minecraft_jar(&options.shared_dir, mc_version).await
}

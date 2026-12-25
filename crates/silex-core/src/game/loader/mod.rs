//! Mod Loader 安装器域（Fabric / NeoForge / Forge / OptiFine）。

mod common;
mod exec;
pub mod fabric;
pub mod forge;
pub mod neoforge;
pub mod optifine;
pub mod processor;
pub mod service;

use std::path::Path;

use crate::error::{CoreError, Result};
use crate::platform::config::StorageLayout;

pub(crate) use crate::platform::fs::write_text_atomic;
pub(crate) use crate::platform::net::fetch_text_with_mirror;

pub use fabric::{
    FABRIC_META_BASE_URL, FabricInstallEvent, FabricInstallOptions, FabricInstallReport,
    FabricInstaller, FabricIntermediaryVersion, FabricLoaderEntry, FabricLoaderVersion,
    FabricProgressCallback,
};
pub use forge::{
    FORGE_MAVEN_BASE_URL, FORGE_METADATA_URL, ForgeInstallEvent, ForgeInstallMode,
    ForgeInstallOptions, ForgeInstallReport, ForgeInstaller, ForgeProgressCallback,
    ForgeVersionEntry, build_forge_installer_url, parse_forge_version_list,
};
pub use neoforge::{
    NEOFORGE_API_BASE_URL, NEOFORGE_MAVEN_BASE_URL, NeoForgeInstallEvent, NeoForgeInstallOptions,
    NeoForgeInstallReport, NeoForgeInstaller, NeoForgeProgressCallback, NeoForgeVersionEntry,
    filter_neoforge_versions, neoforge_version_prefix,
};
pub use optifine::{
    LAUNCHWRAPPER_LEGACY_COORD, LAUNCHWRAPPER_LEGACY_VERSION, OPTIFINE_BMCLAPI_BASE_URL,
    OptiFineInstallEvent, OptiFineInstallMode, OptiFineInstallOptions, OptiFineInstallReport,
    OptiFineInstaller, OptiFineProgressCallback, OptiFineVersionEntry, parse_optifine_version_list,
    split_optifine_version,
};
pub use processor::{
    InstallProfile, ProcessorEvent, ProcessorExecutionReport, ProcessorProgressCallback,
    ProcessorRunOptions, ProcessorRunner, ProcessorSpec, ProfileDataValue,
};
pub use service::{
    LoaderInstallEvent, LoaderInstallOutcome, LoaderInstallRequest, LoaderProgressCallback,
    LoaderService, LoaderVersionSummary,
};

/// 将安装完成的 Mod Loader 绑定到目标方案 A 独立实例的规格。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstanceBinding {
    /// 方案 A 存储根布局（`<silex_root>`）。
    pub layout: StorageLayout,
    /// 目标独立实例稳定 ID。
    pub instance_id: String,
}

impl InstanceBinding {
    /// 基于存储布局与实例 ID 构造绑定描述。
    pub fn new(layout: StorageLayout, instance_id: impl Into<String>) -> Self {
        Self {
            layout,
            instance_id: instance_id.into(),
        }
    }
}

/// 校验版本号或版本 ID 为单一安全路径片段。
///
/// 复用 [`crate::platform::config::validate_safe_id`]（将错误映射为 [`CoreError::InvalidMetadata`]），
/// 并额外拒绝内部空白与 URL 保留字符（`#`、`&`、`%`）。
pub(crate) fn validate_safe_id(label: &str, value: &str) -> Result<()> {
    crate::platform::config::validate_safe_id(label, value).map_err(|err| match err {
        CoreError::InvalidConfig { detail } => CoreError::InvalidMetadata { detail },
        other => other,
    })?;
    if value
        .chars()
        .any(|ch| ch.is_whitespace() || matches!(ch, '#' | '&' | '%'))
    {
        return Err(CoreError::InvalidMetadata {
            detail: format!("unsafe {label} '{value}'"),
        });
    }
    Ok(())
}

/// 构造路径关联的标准 I/O 错误。
pub(crate) fn io_err(path: &Path, source: std::io::Error) -> CoreError {
    CoreError::Io {
        path: path.to_path_buf(),
        source,
    }
}

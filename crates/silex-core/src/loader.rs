//! Mod Loader 安装器域（Fabric / NeoForge / Forge / OptiFine）。

mod common;
mod exec;
pub mod processor;
pub mod providers;
pub mod service;

pub(crate) use crate::net::fetch_text_with_mirror;
pub(crate) use crate::sys::fs::write_text_atomic;
pub use common::InstanceBinding;
pub(crate) use common::{io_err, validate_safe_id};

pub use processor::{
    InstallProfile, ProcessorEvent, ProcessorExecutionReport, ProcessorProgressCallback,
    ProcessorRunOptions, ProcessorRunner, ProcessorSpec, ProfileDataValue,
};
pub use providers::{
    FABRIC_META_BASE_URL, FORGE_MAVEN_BASE_URL, FORGE_METADATA_URL, FabricInstallEvent,
    FabricInstallOptions, FabricInstallReport, FabricInstaller, FabricIntermediaryVersion,
    FabricLoaderEntry, FabricLoaderVersion, FabricProgressCallback, ForgeInstallEvent,
    ForgeInstallMode, ForgeInstallOptions, ForgeInstallReport, ForgeInstaller,
    ForgeProgressCallback, ForgeVersionEntry, LAUNCHWRAPPER_LEGACY_COORD,
    LAUNCHWRAPPER_LEGACY_VERSION, NEOFORGE_API_BASE_URL, NEOFORGE_MAVEN_BASE_URL,
    NeoForgeInstallEvent, NeoForgeInstallOptions, NeoForgeInstallReport, NeoForgeInstaller,
    NeoForgeProgressCallback, NeoForgeVersionEntry, OPTIFINE_BMCLAPI_BASE_URL,
    OptiFineInstallEvent, OptiFineInstallMode, OptiFineInstallOptions, OptiFineInstallReport,
    OptiFineInstaller, OptiFineProgressCallback, OptiFineVersionEntry, build_forge_installer_url,
    fabric, filter_neoforge_versions, forge, neoforge, neoforge_version_prefix, optifine,
    parse_forge_version_list, parse_optifine_version_list, split_optifine_version,
};
pub use service::{
    LoaderInstallEvent, LoaderInstallOutcome, LoaderInstallRequest, LoaderProgressCallback,
    LoaderService, LoaderVersionSummary,
};

//! Mod Loader 安装器域（Fabric / NeoForge / Forge / OptiFine）。

mod common;
mod exec;
pub mod processor;
mod providers;
mod service;

pub(crate) use crate::net::fetch_text_with_mirror;
pub(crate) use crate::sys::fs::write_text_atomic;
pub use common::InstanceBinding;
pub(crate) use common::validate_safe_id;

pub use processor::{
    InstallProfile, ProcessorEvent, ProcessorExecutionReport, ProcessorProgressCallback,
    ProcessorRunOptions, ProcessorRunner, ProcessorSpec, ProfileDataValue,
};
pub use providers::{
    FabricInstallEvent, FabricInstallOptions, FabricInstallReport, FabricInstaller,
    FabricIntermediaryVersion, FabricLoaderEntry, FabricLoaderVersion, FabricProgressCallback,
    ForgeInstallEvent, ForgeInstallMode, ForgeInstallOptions, ForgeInstallReport, ForgeInstaller,
    ForgeProgressCallback, ForgeVersionEntry, LAUNCHWRAPPER_LEGACY_COORD, NeoForgeInstallEvent,
    NeoForgeInstallOptions, NeoForgeInstallReport, NeoForgeInstaller, NeoForgeProgressCallback,
    NeoForgeVersionEntry, OptiFineInstallEvent, OptiFineInstallMode, OptiFineInstallOptions,
    OptiFineInstallReport, OptiFineInstaller, OptiFineProgressCallback, OptiFineTarget,
    OptiFineVersionEntry, build_forge_installer_url, filter_neoforge_versions,
    neoforge_version_prefix, parse_forge_version_list, parse_optifine_version_list,
    split_optifine_version,
};
pub use service::{
    LoaderInstallEvent, LoaderInstallOutcome, LoaderInstallRequest, LoaderProgressCallback,
    LoaderService, LoaderVersionSummary,
};

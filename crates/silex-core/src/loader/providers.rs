//! 四大 Mod Loader 安装器提供方集合（Fabric / Forge / NeoForge / OptiFine）。

pub(super) mod fabric;
pub(super) mod forge;
pub(super) mod neoforge;
pub(super) mod optifine;

pub use fabric::{
    FabricInstallEvent, FabricInstallOptions, FabricInstallReport, FabricInstaller,
    FabricIntermediaryVersion, FabricLoaderEntry, FabricLoaderVersion, FabricProgressCallback,
};
pub use forge::{
    ForgeInstallEvent, ForgeInstallMode, ForgeInstallOptions, ForgeInstallReport, ForgeInstaller,
    ForgeProgressCallback, ForgeVersionEntry, build_forge_installer_url, parse_forge_version_list,
};
pub use neoforge::{
    NeoForgeInstallEvent, NeoForgeInstallOptions, NeoForgeInstallReport, NeoForgeInstaller,
    NeoForgeProgressCallback, NeoForgeVersionEntry, filter_neoforge_versions,
    neoforge_version_prefix,
};
pub use optifine::{
    LAUNCHWRAPPER_LEGACY_COORD, OptiFineInstallEvent, OptiFineInstallMode, OptiFineInstallOptions,
    OptiFineInstallReport, OptiFineInstaller, OptiFineProgressCallback, OptiFineTarget,
    OptiFineVersionEntry, parse_optifine_version_list, split_optifine_version,
};

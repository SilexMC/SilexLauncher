//! 四大 Mod Loader 安装器提供方集合（Fabric / Forge / NeoForge / OptiFine）。

pub mod fabric;
pub mod forge;
pub mod neoforge;
pub mod optifine;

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

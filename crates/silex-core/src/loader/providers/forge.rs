//! Forge 安装器（兼容现代 1.13+ Processor 协议与经典 1.12.2 及以下 `versionInfo` 协议）。

mod installer;
mod legacy;
mod steps;
mod types;

pub use installer::ForgeInstaller;
use installer::{emit_event, wrap_processor_cb};
pub use types::{
    FORGE_MAVEN_BASE_URL, FORGE_METADATA_URL, ForgeInstallEvent, ForgeInstallMode,
    ForgeInstallOptions, ForgeInstallReport, ForgeProgressCallback, ForgeVersionEntry,
    build_forge_installer_url, parse_forge_version_list,
};

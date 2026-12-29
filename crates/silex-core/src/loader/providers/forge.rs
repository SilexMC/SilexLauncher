//! Forge 安装器（兼容现代 1.13+ Processor 协议与经典 1.12.2 及以下 `versionInfo` 协议）。

mod installer;
mod legacy;
mod steps;
mod types;

pub use installer::ForgeInstaller;
pub use types::{
    ForgeInstallEvent, ForgeInstallMode, ForgeInstallOptions, ForgeInstallReport,
    ForgeProgressCallback, ForgeVersionEntry, build_forge_installer_url, parse_forge_version_list,
};

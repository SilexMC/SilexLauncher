//! NeoForge 安装器（支持 1.20.1 过渡版与 1.20.2+ 现代版）。

mod installer;
mod steps;
mod types;

pub use installer::NeoForgeInstaller;
use installer::emit_event;
pub use types::{
    NEOFORGE_API_BASE_URL, NEOFORGE_MAVEN_BASE_URL, NeoForgeInstallEvent, NeoForgeInstallOptions,
    NeoForgeInstallReport, NeoForgeProgressCallback, NeoForgeVersionEntry,
    filter_neoforge_versions, neoforge_version_prefix,
};

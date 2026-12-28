//! OptiFine 安装器（支持独立补丁版本模式与 Forge 共存模组模式）。

mod installer;
mod metadata;
mod patcher;
mod types;

pub use installer::OptiFineInstaller;
use installer::emit_event;
pub(crate) use types::is_optifine_prerelease;
pub use types::{
    LAUNCHWRAPPER_LEGACY_COORD, LAUNCHWRAPPER_LEGACY_VERSION, OPTIFINE_BMCLAPI_BASE_URL,
    OptiFineInstallEvent, OptiFineInstallMode, OptiFineInstallOptions, OptiFineInstallReport,
    OptiFineProgressCallback, OptiFineVersionEntry, parse_optifine_version_list,
    split_optifine_version,
};

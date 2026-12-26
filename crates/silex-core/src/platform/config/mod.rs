//! 应用配置、代理、版本隔离策略与跨平台方案 A 目录布局。

mod id;
pub mod isolation;
pub mod model;
pub mod paths;
pub mod store;

pub use id::validate_safe_id;
pub use isolation::{InstanceIsolationOverride, resolve_game_dir, resolve_game_dir_checked};
pub use model::{
    AppConfig, GlobalLaunchConfig, IsolationPolicy, LauncherVisibility, MirrorPolicy, ProxyConfig,
    WindowSizePreset,
};
pub use paths::{LauncherPaths, StorageLayout};
pub use store::{ConfigLoadOutcome, ConfigLoadStatus, ConfigStore};

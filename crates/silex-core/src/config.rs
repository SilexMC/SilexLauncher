//! Layer 2 应用配置、代理策略、版本隔离策略与跨平台方案 A 目录布局域。

pub mod isolation;
pub mod model;
pub mod paths;
pub mod preferences;
pub mod store;

pub use crate::sys::id::validate_safe_id;
pub use isolation::{InstanceIsolationOverride, resolve_game_dir, resolve_game_dir_checked};
pub use model::{
    AppConfig, CommunityFileNameFormat, GameLanguageSyncMode, GlobalLaunchConfig, IsolationPolicy,
    LauncherVisibility, MirrorPolicy, ModListStyle, ProxyConfig, SourceMirrorMode,
    WindowSizePreset,
};
pub use paths::{LauncherPaths, StorageLayout};
pub use preferences::{
    DEFAULT_ACCENT_ID, DEFAULT_BACKDROP_OPACITY_PERCENT, JavaSettingsConfig,
    MAX_BACKDROP_OPACITY_PERCENT, MIN_BACKDROP_OPACITY_PERCENT, ThemeConfig, ThemeModeConfig,
    WindowBackdropConfig,
};
pub use store::{ConfigLoadOutcome, ConfigLoadStatus, ConfigStore};

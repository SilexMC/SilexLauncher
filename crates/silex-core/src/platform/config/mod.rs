//! 应用配置、代理、版本隔离策略与跨平台方案 A 目录布局。

mod id;
pub mod isolation;
pub mod model;
pub mod paths;
pub mod preferences;
pub mod store;

pub use id::validate_safe_id;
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

impl crate::net::client::HttpClientOptions {
    /// 从应用全局配置提取网络代理设置并构造客户端选项。
    pub fn from_app_config(config: &AppConfig) -> Self {
        Self::from_proxy(config.proxy.clone())
    }
}

impl crate::net::mirror::DefaultMirrorProvider {
    /// 基于全局 [`AppConfig`] 构造分源镜像路由器（文件下载源、版本列表源与社区资源源独立生效）。
    pub fn from_app_config(config: &AppConfig) -> Self {
        Self::with_source_modes(
            config.mirror.clone(),
            config.version_list_mirror,
            config.community_mirror,
        )
    }
}

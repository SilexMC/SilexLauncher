//! 启动器全局配置模型、版本隔离策略与网络代理配置。

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::error::{CoreError, Result};
use crate::platform::config::paths::StorageLayout;

/// 默认最大并发下载数。
const DEFAULT_MAX_CONCURRENT_DOWNLOADS: usize = 32;
/// 社区资源每页默认展示条数。
const DEFAULT_COMMUNITY_PAGE_SIZE: u32 = 20;

/// 下载镜像源策略。
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(tag = "policy", rename_all = "snake_case")]
pub enum MirrorPolicy {
    /// 自动模式（默认）：优先 BMCLAPI，单文件失败自动回退至 Mojang 官方源。
    #[default]
    Auto,
    /// 仅直连 Mojang 官方源。
    OfficialOnly,
    /// 仅使用 BMCLAPI。
    BmclapiOnly,
    /// 自定义镜像基址。
    Custom {
        /// 自定义镜像根地址（例如 `https://mirror.example.com`）。
        base_url: String,
        /// 镜像请求失败时是否回退官方源。
        fallback_official: bool,
    },
}

/// 全局版本隔离策略。
///
/// v0.2 方案 A 已全面切换为独立实例仓完全隔离，移除全局不隔离策略；
/// 保留该单变体枚举供过渡期接口平滑演进。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IsolationPolicy {
    /// 强制隔离：每个实例恒定使用独立工作目录。
    #[default]
    Isolated,
}

/// 网络代理模式。
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(tag = "mode", rename_all = "snake_case")]
pub enum ProxyConfig {
    /// 跟随系统代理设置。
    #[default]
    System,
    /// 直连，不使用任何代理。
    Direct,
    /// 手动指定 HTTP 或 SOCKS5 代理地址（如 `http://127.0.0.1:7890`）。
    Custom {
        /// 代理服务器地址。
        url: String,
    },
}

/// 启动器持久化的全局配置模型（严禁包含任何账号令牌）。
///
/// v0.2 起不再持久化全局 `isolation` 字段；读取旧版 `config.toml` 中的
/// `isolation = "shared"` 或 `isolation = "isolated"` 时会自动容错忽略并平滑升级。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AppConfig {
    /// 启动器统一数据根目录（方案 A：下辖 `shared/`、`resources/`、`instances/`；
    /// 保留 `minecraft_dir` 序列化键名并支持 `silex_root` 别名以兼容旧配置）。
    #[serde(alias = "silex_root")]
    pub minecraft_dir: PathBuf,
    /// 下载镜像策略（默认 BMCLAPI 优先并自动回退官方源）。
    #[serde(default)]
    pub mirror: MirrorPolicy,
    /// 最大并发下载数。
    #[serde(default = "default_max_concurrent_downloads")]
    pub max_concurrent_downloads: usize,
    /// 全局网络代理配置（同时注入下载器与 `mc-authkit`）。
    #[serde(default)]
    pub proxy: ProxyConfig,
    /// 社区资源列表单页展示条数（`1..=100`，默认 `20`）。
    #[serde(default = "default_community_page_size")]
    pub community_page_size: u32,
}

impl AppConfig {
    /// 基于标准应用路径构造默认配置。
    pub fn with_default_minecraft_dir(minecraft_dir: PathBuf) -> Self {
        Self {
            minecraft_dir,
            mirror: MirrorPolicy::Auto,
            max_concurrent_downloads: DEFAULT_MAX_CONCURRENT_DOWNLOADS,
            proxy: ProxyConfig::System,
            community_page_size: DEFAULT_COMMUNITY_PAGE_SIZE,
        }
    }

    /// 返回当前配置的方案 A 存储路径布局视图。
    pub fn storage_layout(&self) -> StorageLayout {
        StorageLayout::new(self.minecraft_dir.clone())
    }

    /// 将配置序列化为可读 TOML 文本。
    pub fn to_toml_string(&self) -> Result<String> {
        toml::to_string_pretty(self).map_err(|err| CoreError::InvalidConfig {
            detail: format!("failed to serialize config to toml: {err}"),
        })
    }

    /// 从 TOML 文本解析配置模型（自动容错忽略旧版 `isolation` 等已废弃字段）。
    pub fn from_toml_str(raw: &str) -> Result<Self> {
        toml::from_str(raw).map_err(|err| CoreError::InvalidConfig {
            detail: format!("failed to parse config toml: {err}"),
        })
    }
}

/// 返回默认最大并发下载数（供 Serde `default` 使用）。
fn default_max_concurrent_downloads() -> usize {
    DEFAULT_MAX_CONCURRENT_DOWNLOADS
}

/// 返回社区资源单页默认条数（供 Serde `default` 使用）。
fn default_community_page_size() -> u32 {
    DEFAULT_COMMUNITY_PAGE_SIZE
}

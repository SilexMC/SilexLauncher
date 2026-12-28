//! 网络代理与下载镜像源策略配置模型。

use serde::{Deserialize, Serialize};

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

/// 独立子源（版本列表源 / 社区资源下载源）的镜像策略。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SourceMirrorMode {
    /// 优先使用国内镜像源（BMCLAPI / MCIM），失败时自动回退官方源（默认）。
    #[default]
    Auto,
    /// 仅使用国内镜像源。
    MirrorOnly,
    /// 仅使用官方源。
    OfficialOnly,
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

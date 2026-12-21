//! 启动器全局配置模型、版本隔离策略与网络代理配置。

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::error::{CoreError, Result};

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
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IsolationPolicy {
    /// 默认开启版本隔离：各版本在 `<mc_root>/versions/<version_id>/` 下独立存放存档、Mod 与配置。
    #[default]
    Isolated,
    /// 全局不隔离：直接使用 `<mc_root>` 作为 `--gameDir`。
    Shared,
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
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AppConfig {
    /// 默认 `.minecraft` 根目录路径。
    pub minecraft_dir: PathBuf,
    /// 全局版本隔离策略（默认开启隔离）。
    pub isolation: IsolationPolicy,
    /// 下载镜像策略（默认 BMCLAPI 优先并自动回退官方源）。
    pub mirror: MirrorPolicy,
    /// 最大并发下载数。
    pub max_concurrent_downloads: usize,
    /// 全局网络代理配置（同时注入下载器与 `mc-authkit`）。
    pub proxy: ProxyConfig,
}

impl AppConfig {
    /// 基于标准应用路径构造默认配置。
    pub fn with_default_minecraft_dir(minecraft_dir: PathBuf) -> Self {
        Self {
            minecraft_dir,
            isolation: IsolationPolicy::Isolated,
            mirror: MirrorPolicy::Auto,
            max_concurrent_downloads: 32,
            proxy: ProxyConfig::System,
        }
    }

    /// 将配置序列化为可读 TOML 文本。
    pub fn to_toml_string(&self) -> Result<String> {
        toml::to_string_pretty(self).map_err(|err| CoreError::InvalidConfig {
            detail: format!("failed to serialize config to toml: {err}"),
        })
    }

    /// 从 TOML 文本解析配置模型。
    pub fn from_toml_str(raw: &str) -> Result<Self> {
        toml::from_str(raw).map_err(|err| CoreError::InvalidConfig {
            detail: format!("failed to parse config toml: {err}"),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::LauncherPaths;

    #[test]
    fn default_config_enables_isolation_and_auto_mirror() -> Result<()> {
        let paths = LauncherPaths::from_root("sandbox");
        let cfg = AppConfig::with_default_minecraft_dir(paths.default_minecraft_dir());
        assert_eq!(cfg.isolation, IsolationPolicy::Isolated);
        assert_eq!(cfg.mirror, MirrorPolicy::Auto);
        assert_eq!(cfg.max_concurrent_downloads, 32);
        assert_eq!(cfg.proxy, ProxyConfig::System);
        assert!(cfg.minecraft_dir.ends_with(".minecraft"));

        let encoded = cfg.to_toml_string()?;
        let decoded = AppConfig::from_toml_str(&encoded)?;
        assert_eq!(decoded, cfg);
        Ok(())
    }
}

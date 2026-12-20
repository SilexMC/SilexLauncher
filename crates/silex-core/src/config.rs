//! 应用配置、代理、版本隔离策略与跨平台目录布局。

use std::path::{Path, PathBuf};

use directories::ProjectDirs;
use serde::{Deserialize, Serialize};

use crate::error::{CoreError, Result};
use crate::mirror::MirrorPolicy;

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

/// 启动器标准跨平台目录集合。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LauncherPaths {
    /// 配置文件目录（存放 `config.toml`、`accounts.toml` 等非敏感索引）。
    pub config_dir: PathBuf,
    /// 数据目录（存放默认 `.minecraft`、缓存工具如 `authlib-injector.jar`）。
    pub data_dir: PathBuf,
    /// 缓存目录（存放清单缓存与临时下载分片）。
    pub cache_dir: PathBuf,
    /// 日志目录（存放脱敏后的启动器运行日志）。
    pub logs_dir: PathBuf,
}

impl LauncherPaths {
    /// 按当前操作系统规范解析 `SilexLauncher` 标准目录。
    pub fn resolve() -> Result<Self> {
        let proj = ProjectDirs::from("org", "SilexMC", "SilexLauncher")
            .ok_or(CoreError::DirectoriesUnavailable)?;
        let config_dir = proj.config_dir().to_path_buf();
        let data_dir = proj.data_local_dir().to_path_buf();
        let cache_dir = proj.cache_dir().to_path_buf();
        let logs_dir = data_dir.join("logs");

        Ok(Self {
            config_dir,
            data_dir,
            cache_dir,
            logs_dir,
        })
    }

    /// 返回默认的游戏根目录（`<data_dir>/.minecraft`）。
    pub fn default_minecraft_dir(&self) -> PathBuf {
        self.data_dir.join(".minecraft")
    }

    /// 返回配置文件路径（`<config_dir>/config.toml`）。
    pub fn config_file(&self) -> PathBuf {
        self.config_dir.join("config.toml")
    }

    /// 返回给定 `.minecraft` 根目录下的 `authlib-injector` 缓存目录。
    pub fn authlib_injector_dir(&self) -> PathBuf {
        self.data_dir.join("tools").join("authlib-injector")
    }

    /// 基于指定基准目录构建独立沙盒路径（主要用于自动化测试）。
    pub fn from_root(root: impl AsRef<Path>) -> Self {
        let root = root.as_ref();
        Self {
            config_dir: root.join("config"),
            data_dir: root.join("data"),
            cache_dir: root.join("cache"),
            logs_dir: root.join("logs"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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

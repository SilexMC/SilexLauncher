//! 启动器跨平台标准目录布局解析。

use std::path::{Path, PathBuf};

use directories::ProjectDirs;

use crate::error::{CoreError, Result};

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

    /// 返回非敏感账号索引文件路径（`<config_dir>/accounts.toml`）。
    pub fn accounts_file(&self) -> PathBuf {
        self.config_dir.join("accounts.toml")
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

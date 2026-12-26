//! 启动器跨平台标准目录布局与方案 A 存储路径解析。
//!
//! v0.2 方案 A 默认将全部核心资产收敛于同一数据根目录 `<silex_root>` 下，确保天然同盘、
//! 100% 命中 NTFS 硬链接：
//! - `<silex_root>/shared/{assets,libraries,versions,runtimes}`：全局共享只读游戏资产
//! - `<silex_root>/resources/{blobs,index.db}`：全局内容寻址资源库（CAS）与 SQLite 索引
//! - `<silex_root>/instances/<instance_id>/`：100% 隔离的独立游戏实例仓

use std::path::{Path, PathBuf};

use directories::ProjectDirs;

use crate::error::{CoreError, Result};
use crate::platform::config::validate_safe_id;

/// 方案 A 统一存储根布局（`<silex_root>/{shared,resources,instances}`）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StorageLayout {
    root: PathBuf,
}

impl StorageLayout {
    /// 基于指定存储根目录构造方案 A 路径布局。
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    /// 返回存储根目录（`<silex_root>`）。
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// 返回全局共享游戏资产根目录（`<silex_root>/shared`）。
    pub fn shared_dir(&self) -> PathBuf {
        self.root.join("shared")
    }

    /// 返回共享资源对象与索引目录（`<silex_root>/shared/assets`）。
    pub fn shared_assets_dir(&self) -> PathBuf {
        self.shared_dir().join("assets")
    }

    /// 返回共享 Maven 依赖库目录（`<silex_root>/shared/libraries`）。
    pub fn shared_libraries_dir(&self) -> PathBuf {
        self.shared_dir().join("libraries")
    }

    /// 返回共享版本元数据与客户端本体目录（`<silex_root>/shared/versions`）。
    pub fn shared_versions_dir(&self) -> PathBuf {
        self.shared_dir().join("versions")
    }

    /// 返回预留的共享 Java 运行时目录（`<silex_root>/shared/runtimes`）。
    pub fn shared_runtimes_dir(&self) -> PathBuf {
        self.shared_dir().join("runtimes")
    }

    /// 返回全局内容寻址资源库根目录（`<silex_root>/resources`）。
    pub fn resources_dir(&self) -> PathBuf {
        self.root.join("resources")
    }

    /// 返回按哈希分桶存放原始文件的 CAS 目录（`<silex_root>/resources/blobs`）。
    pub fn resources_blobs_dir(&self) -> PathBuf {
        self.resources_dir().join("blobs")
    }

    /// 返回全局资源库 SQLite 索引文件路径（`<silex_root>/resources/index.db`）。
    pub fn resources_index_db(&self) -> PathBuf {
        self.resources_dir().join("index.db")
    }

    /// 返回独立实例仓根目录（`<silex_root>/instances`）。
    pub fn instances_dir(&self) -> PathBuf {
        self.root.join("instances")
    }

    /// 返回指定稳定 ID 对应的独立实例目录（`<silex_root>/instances/<instance_id>`）。
    pub fn instance_dir(&self, instance_id: &str) -> PathBuf {
        self.instances_dir().join(instance_id)
    }

    /// 校验 `instance_id` 为安全单段标识符后返回独立实例目录。
    pub fn try_instance_dir(&self, instance_id: &str) -> Result<PathBuf> {
        validate_safe_id("instance_id", instance_id)?;
        Ok(self.instances_dir().join(instance_id))
    }
}

/// 启动器标准跨平台目录集合。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LauncherPaths {
    /// 配置文件目录（存放 `config.toml`、`accounts.toml` 等非敏感索引）。
    pub config_dir: PathBuf,
    /// 数据目录（默认同时作为方案 A 的 `<silex_root>`，并存放 `tools/` 等辅助工具）。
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

    /// 返回默认方案 A 统一存储根目录（`<data_dir>`）。
    pub fn default_silex_root(&self) -> PathBuf {
        self.data_dir.clone()
    }

    /// 返回默认的游戏/存储根目录（方案 A 下等同于 [`Self::default_silex_root`]）。
    pub fn default_minecraft_dir(&self) -> PathBuf {
        self.default_silex_root()
    }

    /// 基于当前 `data_dir` 返回方案 A 存储路径布局视图。
    pub fn storage_layout(&self) -> StorageLayout {
        StorageLayout::new(self.default_silex_root())
    }

    /// 返回全局共享游戏资产根目录（`<data_dir>/shared`）。
    pub fn shared_dir(&self) -> PathBuf {
        self.storage_layout().shared_dir()
    }

    /// 返回共享资源对象与索引目录（`<data_dir>/shared/assets`）。
    pub fn shared_assets_dir(&self) -> PathBuf {
        self.storage_layout().shared_assets_dir()
    }

    /// 返回共享 Maven 依赖库目录（`<data_dir>/shared/libraries`）。
    pub fn shared_libraries_dir(&self) -> PathBuf {
        self.storage_layout().shared_libraries_dir()
    }

    /// 返回共享版本元数据与客户端本体目录（`<data_dir>/shared/versions`）。
    pub fn shared_versions_dir(&self) -> PathBuf {
        self.storage_layout().shared_versions_dir()
    }

    /// 返回预留的共享 Java 运行时目录（`<data_dir>/shared/runtimes`）。
    pub fn shared_runtimes_dir(&self) -> PathBuf {
        self.storage_layout().shared_runtimes_dir()
    }

    /// 返回全局内容寻址资源库根目录（`<data_dir>/resources`）。
    pub fn resources_dir(&self) -> PathBuf {
        self.storage_layout().resources_dir()
    }

    /// 返回全局内容寻址资源库原始文件目录（`<data_dir>/resources/blobs`）。
    pub fn resources_blobs_dir(&self) -> PathBuf {
        self.storage_layout().resources_blobs_dir()
    }

    /// 返回全局内容寻址资源库 SQLite 索引路径（`<data_dir>/resources/index.db`）。
    pub fn resources_index_db(&self) -> PathBuf {
        self.storage_layout().resources_index_db()
    }

    /// 返回独立实例仓根目录（`<data_dir>/instances`）。
    pub fn instances_dir(&self) -> PathBuf {
        self.storage_layout().instances_dir()
    }

    /// 返回指定稳定 ID 的独立实例目录（`<data_dir>/instances/<instance_id>`）。
    pub fn instance_dir(&self, instance_id: &str) -> PathBuf {
        self.storage_layout().instance_dir(instance_id)
    }

    /// 校验 `instance_id` 为安全单段标识符后返回独立实例目录。
    pub fn try_instance_dir(&self, instance_id: &str) -> Result<PathBuf> {
        self.storage_layout().try_instance_dir(instance_id)
    }

    /// 返回配置文件路径（`<config_dir>/config.toml`）。
    pub fn config_file(&self) -> PathBuf {
        self.config_dir.join("config.toml")
    }

    /// 返回非敏感账号索引文件路径（`<config_dir>/accounts.toml`）。
    pub fn accounts_file(&self) -> PathBuf {
        self.config_dir.join("accounts.toml")
    }

    /// 返回 `authlib-injector` 缓存目录。
    pub fn authlib_injector_dir(&self) -> PathBuf {
        self.data_dir.join("tools").join("authlib-injector")
    }

    /// 返回远端响应缓存 SQLite 数据库路径（`<cache_dir>/remote_cache.db`）。
    pub fn remote_cache_db(&self) -> PathBuf {
        self.cache_dir.join("remote_cache.db")
    }

    /// 返回远端图片本地磁盘缓存目录（`<cache_dir>/images`）。
    pub fn image_cache_dir(&self) -> PathBuf {
        self.cache_dir.join("images")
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
    fn cache_paths_resolve_under_cache_dir() {
        let paths = LauncherPaths::from_root("/tmp/silex-test");
        assert_eq!(
            paths.remote_cache_db(),
            paths.cache_dir.join("remote_cache.db")
        );
        assert_eq!(paths.image_cache_dir(), paths.cache_dir.join("images"));
    }
}

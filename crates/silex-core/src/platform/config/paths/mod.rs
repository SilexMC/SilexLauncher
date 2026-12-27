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

/// 便携模式下在可执行文件同级目录生成的默认数据文件夹名称。
pub const PORTABLE_DATA_DIR_NAME: &str = "Silex";

/// 可选的便携数据根目录覆写环境变量名。
pub const DATA_DIR_ENV_VAR: &str = "SILEX_DATA_DIR";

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
    /// 解析 `SilexLauncher` 数据目录布局（Windows 与 Linux AppImage 默认便携模式，macOS `.app` 默认系统用户目录）。
    ///
    /// 解析优先级：
    /// 1. 环境变量 `SILEX_DATA_DIR`（若显式设置且非空）；
    /// 2. 若运行于 macOS `.app/Contents/MacOS/` 应用包内：
    ///    - 当 `.app` 外部同级已存在可写的 `Silex/` 目录时，启用便携模式；
    ///    - 否则走 macOS 标准用户目录（`~/Library/Application Support/...`），避免写入 `.app` 内部导致签名失效或覆盖更新丢存档；
    /// 3. Windows `.exe` / Linux `.AppImage`（自动识别 `$APPIMAGE`）/ 普通可执行文件：
    ///    - 优先使用可执行文件同级的 `Silex/` 便携数据文件夹（仿 PCL / HMCL 便携管理习惯）；
    ///    - 若所在目录不可写（如只读系统目录），安全回退至操作系统用户目录。
    pub fn resolve() -> Result<Self> {
        if let Some(custom_root) = std::env::var_os(DATA_DIR_ENV_VAR)
            .map(PathBuf::from)
            .filter(|p| !p.as_os_str().is_empty())
        {
            return Ok(Self::from_root(custom_root));
        }

        let appimage_env = std::env::var_os("APPIMAGE")
            .map(PathBuf::from)
            .filter(|p| !p.as_os_str().is_empty());

        if let Some(exe_path) = resolve_runtime_exe_path(std::env::current_exe().ok(), appimage_env)
        {
            if let Some(bundle_parent) = macos_app_bundle_parent(&exe_path) {
                let portable_root = bundle_parent.join(PORTABLE_DATA_DIR_NAME);
                if portable_root.is_dir() && is_dir_writable(&portable_root) {
                    return Ok(Self::from_root(portable_root));
                }
                return Self::resolve_system_user_dirs();
            }

            if let Some(exe_dir) = exe_path.parent() {
                let portable_root = exe_dir.join(PORTABLE_DATA_DIR_NAME);
                if is_dir_writable(&portable_root) {
                    return Ok(Self::from_root(portable_root));
                }
                tracing::warn!(
                    path = %portable_root.display(),
                    "portable data directory beside executable is not writable, falling back to system user directory"
                );
            }
        }

        Self::resolve_system_user_dirs()
    }

    /// 按操作系统标准用户目录解析回退路径（`%AppData%` / `%LocalAppData%` 等）。
    fn resolve_system_user_dirs() -> Result<Self> {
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

    /// 基于指定可执行文件所在目录构造便携式目录布局（`<exe_dir>/Silex/{config,data,cache,logs}`）。
    pub fn portable_from_exe_dir(exe_dir: impl AsRef<Path>) -> Self {
        Self::from_root(exe_dir.as_ref().join(PORTABLE_DATA_DIR_NAME))
    }

    /// 确保启动器核心目录（`config`、`data`、`cache`、`logs`）均已在磁盘上创建。
    pub fn ensure_base_dirs(&self) -> Result<()> {
        for dir in [
            &self.config_dir,
            &self.data_dir,
            &self.cache_dir,
            &self.logs_dir,
        ] {
            std::fs::create_dir_all(dir).map_err(|source| CoreError::Io {
                path: dir.clone(),
                source,
            })?;
        }
        Ok(())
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

    /// 返回 3D 皮肤衣柜本地持久化目录（`<data_dir>/skins`）。
    pub fn skins_dir(&self) -> PathBuf {
        self.data_dir.join("skins")
    }

    /// 返回 3D 皮肤静态 WebP 预览图磁盘缓存目录（`<cache_dir>/skin_previews`）。
    pub fn skin_preview_cache_dir(&self) -> PathBuf {
        self.cache_dir.join("skin_previews")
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

/// 解析当前运行时用于便携目录定位的真实可执行文件路径。
///
/// 在 Linux AppImage 运行环境下，`std::env::current_exe()` 指向只读 FUSE 挂载点
/// `/tmp/.mount_.../usr/bin/...`，此时优先使用 AppImage 运行时注入的 `APPIMAGE` 真实路径。
fn resolve_runtime_exe_path(
    current_exe: Option<PathBuf>,
    appimage_env: Option<PathBuf>,
) -> Option<PathBuf> {
    if cfg!(target_os = "linux")
        && let Some(appimage) = appimage_env
        && !appimage.as_os_str().is_empty()
    {
        return Some(appimage);
    }
    current_exe
}

/// 若 `exe_path` 位于 macOS `.app/Contents/MacOS/<bin>` 应用包内，返回 `.app` 所在的父目录。
fn macos_app_bundle_parent(exe_path: &Path) -> Option<PathBuf> {
    let macos_dir = exe_path.parent()?;
    if macos_dir.file_name()?.to_str()? != "MacOS" {
        return None;
    }
    let contents_dir = macos_dir.parent()?;
    if contents_dir.file_name()?.to_str()? != "Contents" {
        return None;
    }
    let bundle_dir = contents_dir.parent()?;
    let ext = bundle_dir.extension()?.to_str()?;
    if !ext.eq_ignore_ascii_case("app") {
        return None;
    }
    bundle_dir.parent().map(Path::to_path_buf)
}

/// 探测目标便携数据目录是否可创建并写入临时探测文件，探测完成后立即清理。
fn is_dir_writable(dir: &Path) -> bool {
    let created = if dir.exists() {
        false
    } else if std::fs::create_dir_all(dir).is_ok() {
        true
    } else {
        return false;
    };

    let probe = dir.join(format!(".silex_write_probe_{}", std::process::id()));
    let writable = std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .open(&probe)
        .is_ok();
    let _ = std::fs::remove_file(&probe);

    if !writable && created {
        let _ = std::fs::remove_dir(dir);
    }
    writable
}

#[cfg(test)]
#[path = "../../../../tests/config/paths.rs"]
mod tests;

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

/// 默认自定义启动信息（显示在游戏主界面左下角与 F3 调试左上角）。
const DEFAULT_CUSTOM_INFO: &str = "SilexLauncher";
/// 默认全局 JVM 参数头部。
const DEFAULT_GLOBAL_JVM_ARGS: &str = "-XX:+UseG1GC -XX:-UseAdaptiveSizePolicy -XX:-OmitStackTraceInFastThrow -Dlog4j2.formatMsgNoLookups=true";

/// 游戏启动后的启动器窗口可见性策略。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LauncherVisibility {
    /// 游戏启动后保持不变。
    #[default]
    KeepOpen,
    /// 游戏启动后收纳到托盘/最小化。
    MinimizeToTray,
    /// 游戏启动后关闭启动器。
    CloseOnLaunch,
}

/// 全局默认游戏窗口尺寸策略。
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(tag = "mode", rename_all = "snake_case")]
pub enum WindowSizePreset {
    /// 使用 Minecraft 默认窗口尺寸（854×480）。
    #[default]
    Default,
    /// 以全屏模式启动（传入 `--fullscreen`）。
    Fullscreen,
    /// 自定义固定窗口宽高。
    Custom {
        /// 窗口宽度（px）。
        width: u32,
        /// 窗口高度（px）。
        height: u32,
    },
}

/// 启动器全局启动与高级启动选项配置（持久化至 `config.toml`）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GlobalLaunchConfig {
    /// 是否自动分配游戏内存。
    #[serde(default = "default_true")]
    pub memory_auto: bool,
    /// 手动模式最大内存（MiB）。
    #[serde(default = "default_max_memory_mb")]
    pub memory_max_mb: u32,
    /// 手动模式初始内存（MiB）。
    #[serde(default = "default_min_memory_mb")]
    pub memory_min_mb: u32,
    /// 游戏窗口大小策略。
    #[serde(default)]
    pub window_size: WindowSizePreset,
    /// 游戏启动后的启动器可见性策略。
    #[serde(default)]
    pub launcher_visibility: LauncherVisibility,
    /// 自定义信息（注入 `--versionType`，显示在游戏主界面左下角与 F3 左上角）。
    #[serde(default = "default_custom_info")]
    pub custom_info: String,
    /// 高级选项：全局 JVM 参数头部。
    #[serde(default = "default_global_jvm_args")]
    pub jvm_args: String,
    /// 高级选项：全局游戏参数尾部。
    #[serde(default)]
    pub game_args: String,
    /// 高级选项：启动前执行命令。
    #[serde(default)]
    pub pre_launch_command: String,
    /// 高级选项：要求 Java 使用高性能显卡。
    #[serde(default = "default_true")]
    pub high_perf_gpu: bool,
    /// 高级选项：使用 `java.exe` 而不是 `javaw.exe`。
    #[serde(default)]
    pub prefer_java_exe: bool,
    /// 高级选项：锁定内存分配（`-Xms = -Xmx`）。
    #[serde(default)]
    pub lock_memory: bool,
}

impl Default for GlobalLaunchConfig {
    fn default() -> Self {
        Self {
            memory_auto: true,
            memory_max_mb: default_max_memory_mb(),
            memory_min_mb: default_min_memory_mb(),
            window_size: WindowSizePreset::Default,
            launcher_visibility: LauncherVisibility::KeepOpen,
            custom_info: default_custom_info(),
            jvm_args: default_global_jvm_args(),
            game_args: String::new(),
            pre_launch_command: String::new(),
            high_perf_gpu: true,
            prefer_java_exe: false,
            lock_memory: false,
        }
    }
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
    /// 启动前是否自动将实例游戏语言（`options.txt` 的 `lang`）同步为启动器语言。
    #[serde(default = "default_true")]
    pub auto_game_language: bool,
    /// 全局启动选项与高级启动选项。
    #[serde(default)]
    pub launch: GlobalLaunchConfig,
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
            auto_game_language: true,
            launch: GlobalLaunchConfig::default(),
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

fn default_true() -> bool {
    true
}

fn default_max_memory_mb() -> u32 {
    4096
}

fn default_min_memory_mb() -> u32 {
    512
}

fn default_custom_info() -> String {
    DEFAULT_CUSTOM_INFO.to_owned()
}

fn default_global_jvm_args() -> String {
    DEFAULT_GLOBAL_JVM_ARGS.to_owned()
}

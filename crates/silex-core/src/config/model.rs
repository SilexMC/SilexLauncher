//! 启动器全局配置模型、版本隔离策略与网络代理配置。

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::config::paths::StorageLayout;
use crate::config::preferences::{JavaSettingsConfig, ThemeConfig};
use crate::error::{CoreError, Result};
pub use crate::net::policy::{MirrorPolicy, ProxyConfig, SourceMirrorMode};

/// 默认最大并发下载数。
const DEFAULT_MAX_CONCURRENT_DOWNLOADS: usize = 32;
/// 社区资源每页默认展示条数。
const DEFAULT_COMMUNITY_PAGE_SIZE: u32 = 20;

/// 社区资源下载落盘文件名格式。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CommunityFileNameFormat {
    /// `[项目名] 原始文件名`（例如 `[Create] create-1.21.1-6.0.4.jar`）。
    BracketTitle,
    /// 保持原始文件名（默认，例如 `create-1.21.1-6.0.4.jar`）。
    #[default]
    Original,
    /// `项目名 - 原始文件名`（例如 `Create - create-1.21.1-6.0.4.jar`）。
    DashTitle,
}

impl CommunityFileNameFormat {
    /// 按当前格式为下载的社区资源生成安全的单段落盘文件名。
    pub fn format_file_name(self, original_file_name: &str, project_title: Option<&str>) -> String {
        if matches!(self, Self::Original) {
            return original_file_name.to_owned();
        }
        let Some(raw_title) = project_title else {
            return original_file_name.to_owned();
        };
        let cleaned = sanitize_title_for_filename(raw_title);
        if cleaned.is_empty() {
            return original_file_name.to_owned();
        }
        let orig_lower = original_file_name.to_ascii_lowercase();
        let cleaned_lower = cleaned.to_ascii_lowercase();
        if orig_lower.starts_with(&format!("[{cleaned_lower}]"))
            || orig_lower.starts_with(&format!("{cleaned_lower} - "))
        {
            return original_file_name.to_owned();
        }
        match self {
            Self::BracketTitle => format!("[{cleaned}] {original_file_name}"),
            Self::DashTitle => format!("{cleaned} - {original_file_name}"),
            Self::Original => original_file_name.to_owned(),
        }
    }
}

/// 清洗项目标题中的非法文件名字符并限制前缀长度，确保生成的单段文件名跨平台安全。
fn sanitize_title_for_filename(raw: &str) -> String {
    let mut out = String::new();
    let mut prev_space = false;
    for ch in raw.chars() {
        let forbidden =
            matches!(ch, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|') || ch.is_control();
        if forbidden || ch.is_whitespace() {
            if !out.is_empty() && !prev_space {
                out.push(' ');
                prev_space = true;
            }
        } else {
            out.push(ch);
            prev_space = false;
        }
        if out.chars().count() >= 48 {
            break;
        }
    }
    out.trim().trim_end_matches('.').to_owned()
}

/// 实例内容页模组列表展示样式。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ModListStyle {
    /// 标题显示模组名称，详情显示作者与文件名（默认）。
    #[default]
    TitleAndFile,
    /// 标题显示原始文件名，详情显示模组名称。
    FileAndTitle,
    /// 仅显示原始文件名。
    FileOnly,
}

/// 启动前将启动器语言同步至实例 `options.txt`（`lang:` 字段）的策略。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GameLanguageSyncMode {
    /// 不同步，保持游戏原有语言设置。
    Off,
    /// 仅在实例尚无 `options.txt` 时首次创建并写入，后续保留玩家在游戏内的修改（默认）。
    #[default]
    FirstLaunchOnly,
    /// 每次启动均强制将 `options.txt` 的 `lang:` 覆写为当前启动器语言。
    Always,
}

/// 兼容旧版布尔字段 `auto_game_language`（`true => FirstLaunchOnly`，`false => Off`）
/// 与新版枚举字符串的反序列化器。
fn deserialize_game_language_sync_mode<'de, D>(
    deserializer: D,
) -> std::result::Result<GameLanguageSyncMode, D::Error>
where
    D: serde::Deserializer<'de>,
{
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum RawMode {
        Bool(bool),
        Mode(GameLanguageSyncMode),
    }

    match RawMode::deserialize(deserializer)? {
        RawMode::Bool(true) => Ok(GameLanguageSyncMode::FirstLaunchOnly),
        RawMode::Bool(false) => Ok(GameLanguageSyncMode::Off),
        RawMode::Mode(mode) => Ok(mode),
    }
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

/// 点击主窗口关闭按钮时的动作策略。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CloseWindowAction {
    /// 收纳至系统托盘（默认；非 Windows 平台安全回退为最小化）。
    #[default]
    HideToTray,
    /// 最小化至任务栏。
    Minimize,
    /// 直接退出启动器。
    Quit,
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

/// 高级运行时开关标志（以扁平字段序列化进 `config.toml` 的 `[launch]` 节）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct LaunchRuntimeFlags {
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

impl Default for LaunchRuntimeFlags {
    fn default() -> Self {
        Self {
            high_perf_gpu: true,
            prefer_java_exe: false,
            lock_memory: false,
        }
    }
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
    /// 高级运行时开关（高性能显卡、优先 `java.exe`、锁定内存分配）。
    #[serde(flatten, default)]
    pub runtime_flags: LaunchRuntimeFlags,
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
            runtime_flags: LaunchRuntimeFlags::default(),
        }
    }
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
    /// 游戏版本与加载器列表源策略（默认 BMCLAPI 优先并自动回退官方源）。
    #[serde(default)]
    pub version_list_mirror: SourceMirrorMode,
    /// 安装新实例完成后是否自动选中为当前活跃实例。
    #[serde(default = "default_true")]
    pub auto_select_new_instance: bool,
    /// 社区资源（Modrinth）下载源策略（默认 MCIM 优先并自动回退官方源）。
    #[serde(default)]
    pub community_mirror: SourceMirrorMode,
    /// 社区资源下载落盘文件名格式。
    #[serde(default)]
    pub community_file_name_format: CommunityFileNameFormat,
    /// 实例模组列表展示样式。
    #[serde(default)]
    pub mod_list_style: ModListStyle,
    /// 最大并发下载数。
    #[serde(default = "default_max_concurrent_downloads")]
    pub max_concurrent_downloads: usize,
    /// 全局网络代理配置（同时注入下载器与 `mc-authkit`）。
    #[serde(default)]
    pub proxy: ProxyConfig,
    /// 社区资源列表单页展示条数（`1..=100`，默认 `20`）。
    #[serde(default = "default_community_page_size")]
    pub community_page_size: u32,
    /// 启动前同步实例游戏语言（`options.txt` 的 `lang:`）的策略。
    ///
    /// 兼容旧版 `auto_game_language` 布尔字段（`true` 映射为 `FirstLaunchOnly`，`false` 映射为 `Off`）。
    #[serde(
        default,
        alias = "auto_game_language",
        deserialize_with = "deserialize_game_language_sync_mode"
    )]
    pub game_language_sync: GameLanguageSyncMode,
    /// 用户显式选择的界面语言代码（如 `"zh-CN"`、`"en-US"`；`None` 表示首次按系统环境探测）。
    #[serde(default)]
    pub locale: Option<String>,
    /// 外观主题、强调色与窗口毛玻璃材质配置。
    #[serde(default)]
    pub theme: ThemeConfig,
    /// 全局 Java 选择模式、手动导入列表与托管下载源配置。
    #[serde(default)]
    pub java: JavaSettingsConfig,
    /// 是否启用诊断日志开关。
    #[serde(default)]
    pub diagnostic_log: bool,
    /// 是否在顶部导航栏用户胶囊左侧显示日志快捷按钮。
    #[serde(default = "default_true")]
    pub show_header_log_button: bool,
    /// 点击主窗口关闭按钮时的动作策略（默认收纳至系统托盘）。
    #[serde(default)]
    pub close_window_action: CloseWindowAction,
    /// 检查更新时是否包含预发布版本（`None` 表示按当前应用版本是否为预发布版自动决定）。
    #[serde(default)]
    pub update_include_prerelease: Option<bool>,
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
            version_list_mirror: SourceMirrorMode::Auto,
            auto_select_new_instance: true,
            community_mirror: SourceMirrorMode::Auto,
            community_file_name_format: CommunityFileNameFormat::Original,
            mod_list_style: ModListStyle::TitleAndFile,
            max_concurrent_downloads: DEFAULT_MAX_CONCURRENT_DOWNLOADS,
            proxy: ProxyConfig::System,
            community_page_size: DEFAULT_COMMUNITY_PAGE_SIZE,
            game_language_sync: GameLanguageSyncMode::FirstLaunchOnly,
            locale: None,
            theme: ThemeConfig::default(),
            java: JavaSettingsConfig::default(),
            diagnostic_log: false,
            show_header_log_button: true,
            close_window_action: CloseWindowAction::HideToTray,
            update_include_prerelease: None,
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

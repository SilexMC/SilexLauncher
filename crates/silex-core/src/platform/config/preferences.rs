//! 启动器外观主题与 Java 运行时持久化配置模型。

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::platform::java::JavaRuntimeSource;

/// 默认强调色短标识符。
pub const DEFAULT_ACCENT_ID: &str = "sky";
/// 默认毛玻璃背景不透明度百分比（`72%`）。
pub const DEFAULT_BACKDROP_OPACITY_PERCENT: u8 = 72;
/// 最小允许毛玻璃背景不透明度百分比（`20%`）。
pub const MIN_BACKDROP_OPACITY_PERCENT: u8 = 20;
/// 最大允许毛玻璃背景不透明度百分比（`95%`）。
pub const MAX_BACKDROP_OPACITY_PERCENT: u8 = 95;

/// 持久化的界面明暗模式。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ThemeModeConfig {
    /// 深黑曜石板岩暗色模式（默认）。
    #[default]
    Dark,
    /// 亮色矿石模式。
    Light,
}

/// 持久化的窗口级系统毛玻璃材质模式。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WindowBackdropConfig {
    /// 关闭（纯色不透明窗口，默认）。
    #[default]
    Opaque,
    /// 系统模糊毛玻璃（Blur / Acrylic）。
    Blurred,
    /// Windows 11 Mica 云母材质。
    Mica,
    /// Windows 11 Mica Alt 标签页云母材质。
    MicaAlt,
}

/// 启动器外观与主题持久化配置。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ThemeConfig {
    /// 是否跟随操作系统深浅色外观自动切换。
    #[serde(default)]
    pub follow_system: bool,
    /// 手动选择的明暗模式（未开启跟随系统时生效）。
    #[serde(default)]
    pub mode: ThemeModeConfig,
    /// 强调色短标识符（如 `"sky"`、`"teal"`、`"rose"`）。
    #[serde(default = "default_accent_id")]
    pub accent: String,
    /// 窗口级系统毛玻璃材质模式。
    #[serde(default)]
    pub backdrop: WindowBackdropConfig,
    /// 毛玻璃启用时的背景不透明度百分比（`20..=95`，默认 `72`）。
    #[serde(default = "default_backdrop_opacity_percent")]
    pub backdrop_opacity_percent: u8,
}

impl ThemeConfig {
    /// 将浮点透明度（`0.20..=0.95`）归一化为持久化整数百分比（`20..=95`）。
    pub fn opacity_f32_to_percent(opacity: f32) -> u8 {
        let pct = (opacity * 100.0).round();
        let clamped = pct.clamp(
            f32::from(MIN_BACKDROP_OPACITY_PERCENT),
            f32::from(MAX_BACKDROP_OPACITY_PERCENT),
        );
        clamped as u8
    }

    /// 返回钳制后的毛玻璃背景浮点不透明度（`0.20..=0.95`）。
    pub fn clamped_opacity_f32(&self) -> f32 {
        let pct = self
            .backdrop_opacity_percent
            .clamp(MIN_BACKDROP_OPACITY_PERCENT, MAX_BACKDROP_OPACITY_PERCENT);
        f32::from(pct) / 100.0
    }
}

impl Default for ThemeConfig {
    fn default() -> Self {
        Self {
            follow_system: false,
            mode: ThemeModeConfig::Dark,
            accent: default_accent_id(),
            backdrop: WindowBackdropConfig::Opaque,
            backdrop_opacity_percent: default_backdrop_opacity_percent(),
        }
    }
}

/// 启动器全局 Java 选择与托管下载源持久化配置。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct JavaSettingsConfig {
    /// 是否按游戏版本需求自动匹配最合适的 Java 运行时（默认开启）。
    #[serde(default = "default_true")]
    pub auto_select: bool,
    /// 关闭自动选择时，用户手动指定的全局 Java 可执行文件路径。
    #[serde(default)]
    pub selected_java_path: Option<PathBuf>,
    /// 托管 Java 运行时下载源偏好。
    #[serde(default)]
    pub download_source: JavaRuntimeSource,
    /// 用户手动导入的外部 Java 可执行文件路径列表（启动与刷新时自动探测并去重合并）。
    #[serde(default)]
    pub custom_java_paths: Vec<PathBuf>,
}

impl Default for JavaSettingsConfig {
    fn default() -> Self {
        Self {
            auto_select: true,
            selected_java_path: None,
            download_source: JavaRuntimeSource::Auto,
            custom_java_paths: Vec::new(),
        }
    }
}

fn default_accent_id() -> String {
    DEFAULT_ACCENT_ID.to_owned()
}

fn default_backdrop_opacity_percent() -> u8 {
    DEFAULT_BACKDROP_OPACITY_PERCENT
}

fn default_true() -> bool {
    true
}

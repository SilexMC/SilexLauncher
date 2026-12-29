//! 语言、主题、系统毛玻璃与本机内存策略等全局偏好辅助。

use std::time::{Duration, Instant};

use gpui_kit::{App, WindowAppearance};
use silex_core::config::{GlobalLaunchConfig, ThemeConfig, ThemeModeConfig};
use silex_core::instance::DEFAULT_MAX_MEMORY_MB;
use silex_core::sys::memory::{SystemMemoryInfo, probe_system_memory};

use crate::ui::theme::{AccentId, SilexTheme, SilexThemeMode, WindowBackdropMode};

/// 社区资源单页展示条数可选预设（Modrinth API 上限 100）。
pub(crate) const COMMUNITY_PAGE_SIZE_OPTIONS: &[u32] = &[10, 20, 30, 50, 100];
/// 社区资源单页最小展示条数。
pub(crate) const MIN_COMMUNITY_PAGE_SIZE: u32 = 1;
/// 社区资源单页最大展示条数。
pub(crate) const MAX_COMMUNITY_PAGE_SIZE: u32 = 100;

/// 将社区资源单页展示条数钳制在 Modrinth API 合法区间 `[1, 100]`。
pub(crate) const fn clamp_community_page_size(value: u32) -> u32 {
    if value < MIN_COMMUNITY_PAGE_SIZE {
        MIN_COMMUNITY_PAGE_SIZE
    } else if value > MAX_COMMUNITY_PAGE_SIZE {
        MAX_COMMUNITY_PAGE_SIZE
    } else {
        value
    }
}

/// 带 2 秒节流缓存的本机物理内存探测辅助。
pub(crate) fn cached_system_memory(
    cache: &mut Option<(Instant, Option<SystemMemoryInfo>)>,
) -> Option<SystemMemoryInfo> {
    const REFRESH_INTERVAL: Duration = Duration::from_secs(2);
    let now = Instant::now();
    if let Some((updated_at, info)) = *cache
        && now.duration_since(updated_at) < REFRESH_INTERVAL
    {
        return info;
    }
    let info = probe_system_memory();
    *cache = Some((now, info));
    info
}

/// 根据实例覆写、全局启动配置与本机内存探测，解析当前生效的游戏最大内存（MiB）。
pub(crate) fn resolve_effective_max_memory_mb(
    instance_override_mb: Option<u32>,
    launch_cfg: &GlobalLaunchConfig,
    sys_memory: Option<SystemMemoryInfo>,
) -> u32 {
    if let Some(mb) = instance_override_mb {
        return mb.max(512);
    }
    if launch_cfg.memory_auto {
        return sys_memory
            .map(|m| m.recommend(None).max_mb)
            .unwrap_or(DEFAULT_MAX_MEMORY_MB);
    }
    launch_cfg.memory_max_mb.max(512)
}

/// 应用「跟随系统主题」开关对应的目标明暗模式并立即生效。
pub(crate) fn apply_follow_system_theme(
    cx: &mut App,
    follow: bool,
    system_appearance: WindowAppearance,
    configured_mode: ThemeModeConfig,
) {
    let cur = SilexTheme::current(cx);
    let target_mode = if follow {
        SilexThemeMode::from_window_appearance(system_appearance)
    } else {
        SilexThemeMode::from_config(configured_mode)
    };
    SilexTheme::apply(cx, target_mode, cur.accent);
}

/// 若启用了「跟随系统主题」，按操作系统窗口外观实时同步明暗模式（不触发写盘）。
pub(crate) fn sync_system_theme_if_following(
    cx: &mut App,
    follow_system: bool,
    system_appearance: WindowAppearance,
) {
    if !follow_system {
        return;
    }
    let cur = SilexTheme::current(cx);
    let target_mode = SilexThemeMode::from_window_appearance(system_appearance);
    if cur.mode != target_mode {
        SilexTheme::apply(cx, target_mode, cur.accent);
        cx.refresh_windows();
    }
}

/// 应用明暗主题与强调色。
pub(crate) fn apply_theme(cx: &mut App, mode: SilexThemeMode, accent: AccentId) {
    SilexTheme::apply(cx, mode, accent);
}

/// 应用窗口级系统毛玻璃材质与不透明度并返回持久化百分比值。
pub(crate) fn apply_backdrop(
    cx: &mut App,
    backdrop: WindowBackdropMode,
    backdrop_opacity: f32,
) -> u8 {
    SilexTheme::apply_backdrop(cx, backdrop, backdrop_opacity);
    ThemeConfig::opacity_f32_to_percent(backdrop_opacity)
}

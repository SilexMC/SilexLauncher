//! 全局应用状态辅助动作（路由快捷入口、系统内存探测、语言/主题/毛玻璃、Toast 与目录打开）。

use std::time::{Duration, Instant};

use gpui_kit::{AnyWindowHandle, App, WindowAppearance};
use silex_core::config::{GlobalLaunchConfig, ThemeConfig};
use silex_core::instance::DEFAULT_MAX_MEMORY_MB;
use silex_core::platform::memory::{SystemMemoryInfo, probe_system_memory};

use super::{AppState, NavRoute, SettingsSection, ToastItem, ToastKind};
use crate::infra::i18n::{self, AppLocale};
use crate::ui::theme::{AccentId, SilexTheme, SilexThemeMode, WindowBackdropMode};

#[allow(dead_code)]
impl AppState {
    /// 切换顶栏主路由并刷新窗口。
    pub(crate) fn set_route(cx: &mut App, route: NavRoute) {
        Self::transition_route(cx, route, None);
    }

    /// 切换至设置页并直达指定子分区。
    pub(crate) fn open_settings_section(cx: &mut App, section: SettingsSection) {
        Self::transition_route(cx, NavRoute::Settings, Some(section));
    }

    /// 切换至设置 → Java 分区，自动展开下载面板并高亮指定缺失的 Java 主版本。
    pub(crate) fn open_java_download_guide(cx: &mut App, required_major: u32) {
        cx.global_mut::<Self>().pending_java_download_major = Some(required_major);
        Self::transition_route(cx, NavRoute::Settings, Some(SettingsSection::Java));
    }

    /// 获取带 2 秒节流缓存的本机物理内存探测快照。
    pub(crate) fn cached_system_memory(cx: &mut App) -> Option<SystemMemoryInfo> {
        const REFRESH_INTERVAL: Duration = Duration::from_secs(2);
        let now = Instant::now();
        let state = cx.global_mut::<Self>();
        if let Some((updated_at, info)) = state.sys_memory_cache
            && now.duration_since(updated_at) < REFRESH_INTERVAL
        {
            return info;
        }
        let info = probe_system_memory();
        state.sys_memory_cache = Some((now, info));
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

    /// 热切换界面语言、持久化至 `config.toml` 并显式刷新全部窗口（同步更新独立日志窗）。
    pub(crate) fn set_locale(cx: &mut App, locale: AppLocale) {
        cx.global_mut::<Self>().locale = locale;
        i18n::apply_locale(locale);
        crate::state::settings::update_and_persist_config(
            cx,
            move |cfg| cfg.locale = Some(locale.code().to_owned()),
            None,
        );
    }

    /// 热切换明暗主题与强调色、持久化至 `config.toml` 并刷新全部窗口。
    pub(crate) fn set_theme(cx: &mut App, mode: SilexThemeMode, accent: AccentId) {
        SilexTheme::apply(cx, mode, accent);
        crate::state::settings::update_and_persist_config(
            cx,
            move |cfg| {
                cfg.theme.mode = mode.to_config();
                cfg.theme.accent = accent.id().to_owned();
            },
            None,
        );
    }

    /// 切换「跟随系统主题」开关并持久化至 `config.toml`；开启时立即同步当前系统外观，关闭时恢复手动模式。
    pub(crate) fn set_follow_system_theme(
        cx: &mut App,
        follow: bool,
        system_appearance: WindowAppearance,
    ) {
        let cur = SilexTheme::current(cx);
        let target_mode = if follow {
            SilexThemeMode::from_window_appearance(system_appearance)
        } else {
            SilexThemeMode::from_config(cx.global::<Self>().config.theme.mode)
        };
        SilexTheme::apply(cx, target_mode, cur.accent);
        crate::state::settings::update_and_persist_config(
            cx,
            move |cfg| cfg.theme.follow_system = follow,
            None,
        );
    }

    /// 若当前启用了「跟随系统主题」，按操作系统窗口外观实时同步明暗模式（不触发写盘）。
    pub(crate) fn sync_system_theme_if_following(
        cx: &mut App,
        system_appearance: WindowAppearance,
    ) {
        if !cx.global::<Self>().config.theme.follow_system {
            return;
        }
        let cur = SilexTheme::current(cx);
        let target_mode = SilexThemeMode::from_window_appearance(system_appearance);
        if cur.mode != target_mode {
            SilexTheme::apply(cx, target_mode, cur.accent);
            cx.refresh_windows();
        }
    }

    /// 实时预览窗口级系统毛玻璃材质与背景不透明度（滑块拖动期间使用，不触发写盘）。
    pub(crate) fn set_backdrop_preview(
        cx: &mut App,
        backdrop: WindowBackdropMode,
        backdrop_opacity: f32,
    ) {
        SilexTheme::apply_backdrop(cx, backdrop, backdrop_opacity);
        cx.refresh_windows();
    }

    /// 热切换窗口级系统毛玻璃材质与背景不透明度、持久化至 `config.toml` 并刷新全部窗口。
    pub(crate) fn set_backdrop(cx: &mut App, backdrop: WindowBackdropMode, backdrop_opacity: f32) {
        SilexTheme::apply_backdrop(cx, backdrop, backdrop_opacity);
        let opacity_percent = ThemeConfig::opacity_f32_to_percent(backdrop_opacity);
        crate::state::settings::update_and_persist_config(
            cx,
            move |cfg| {
                cfg.theme.backdrop = backdrop.to_config();
                cfg.theme.backdrop_opacity_percent = opacity_percent;
            },
            None,
        );
    }

    /// 记录或清理独立日志窗口句柄。
    pub(crate) fn set_log_window(cx: &mut App, handle: Option<AnyWindowHandle>) {
        cx.global_mut::<Self>().log_window = handle;
    }

    /// 注册独立日志窗口打开或聚焦回调（由应用壳层在初始化阶段注入）。
    pub(crate) fn set_log_window_opener(cx: &mut App, opener: fn(&mut App)) {
        cx.global_mut::<Self>().log_window_opener = Some(opener);
    }

    /// 调用已注册的回调打开或聚焦独立日志窗口。
    pub(crate) fn open_log_window(cx: &mut App) {
        if let Some(opener) = cx.global::<Self>().log_window_opener {
            opener(cx);
        } else {
            tracing::warn!("log window opener has not been registered");
        }
    }

    /// 推入一条 Toast 通知（到时自动消失，也可点击提前关闭）。
    pub(crate) fn push_toast(cx: &mut App, kind: ToastKind, message: impl Into<String>) -> u64 {
        let state = cx.global_mut::<Self>();
        let id = state.next_toast_id;
        state.next_toast_id = state.next_toast_id.saturating_add(1);
        state.toasts.push(ToastItem {
            id,
            kind,
            message: message.into(),
        });
        cx.refresh_windows();

        let ttl = match kind {
            ToastKind::Error => Duration::from_secs(5),
            ToastKind::Info | ToastKind::Success | ToastKind::Warning => {
                Duration::from_millis(3500)
            }
        };
        cx.spawn(async move |cx| {
            cx.background_executor().timer(ttl).await;
            cx.update(|cx| Self::dismiss_toast(cx, id));
        })
        .detach();

        id
    }

    /// 切换主页右下角灵动状态岛的当前卡片索引。
    pub(crate) fn set_home_activity_index(cx: &mut App, index: usize) {
        let state = cx.global_mut::<Self>();
        if state.home_activity_index != index {
            state.home_activity_index = index;
            cx.refresh_windows();
        }
    }

    /// 按滚轮偏移循环切换主页右下角灵动状态岛卡片。
    pub(crate) fn cycle_home_activity(cx: &mut App, delta: isize, total: usize) {
        if total <= 1 {
            return;
        }
        let state = cx.global_mut::<Self>();
        let cur = state.home_activity_index % total;
        let next = (cur as isize + delta).rem_euclid(total as isize) as usize;
        state.home_activity_index = next;
        cx.refresh_windows();
    }

    /// 在系统文件管理器中打开指定目录（若目录尚不存在则先自动创建，避免 Windows Explorer 回退到「文档」）。
    pub(crate) fn open_folder(path: &std::path::Path) {
        if !path.exists() {
            let _ = std::fs::create_dir_all(path);
        }
        #[cfg(target_os = "windows")]
        let _ = std::process::Command::new("explorer").arg(path).spawn();
        #[cfg(target_os = "macos")]
        let _ = std::process::Command::new("open").arg(path).spawn();
        #[cfg(all(unix, not(target_os = "macos")))]
        let _ = std::process::Command::new("xdg-open").arg(path).spawn();
    }

    /// 关闭指定 ID 的 Toast 通知。
    pub(crate) fn dismiss_toast(cx: &mut App, id: u64) {
        let state = cx.global_mut::<Self>();
        let before = state.toasts.len();
        state.toasts.retain(|item| item.id != id);
        if state.toasts.len() != before {
            cx.refresh_windows();
        }
    }
}

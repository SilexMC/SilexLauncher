//! `silex-app` 主题系统与 `gpui-kit` 全局主题同步入口。

pub(crate) mod palettes;
pub(crate) mod tokens;

use gpui_kit::component::Theme;
use gpui_kit::{App, BoxShadow, Global};
use silex_core::config::ThemeConfig;

pub(crate) use palettes::{AccentId, AccentPalette, SilexThemeMode, WindowBackdropMode};
pub(crate) use tokens::{LayoutTokens, ThemeTokens};

/// 默认毛玻璃背景不透明度。
pub(crate) const DEFAULT_BACKDROP_OPACITY: f32 = 0.72;

/// 注册在 GPUI 全局上下文中的 SilexLauncher 主题状态。
#[derive(Debug, Clone, Copy)]
#[allow(dead_code)]
pub(crate) struct SilexTheme {
    /// 当前明暗模式。
    pub(crate) mode: SilexThemeMode,
    /// 当前强调色标识。
    pub(crate) accent: AccentId,
    /// 当前窗口级系统毛玻璃材质。
    pub(crate) backdrop: WindowBackdropMode,
    /// 毛玻璃启用时的背景不透明度（`0.20..=0.95`）。
    pub(crate) backdrop_opacity: f32,
    /// 当前强调色板。
    pub(crate) palette: AccentPalette,
    /// 当前解析后的全量语义化 Token。
    pub(crate) tokens: ThemeTokens,
}

impl Global for SilexTheme {}

impl SilexTheme {
    /// 构造指定模式与强调色的主题状态。
    pub(crate) fn new(mode: SilexThemeMode, accent: AccentId) -> Self {
        Self::with_backdrop(
            mode,
            accent,
            WindowBackdropMode::Opaque,
            DEFAULT_BACKDROP_OPACITY,
        )
    }

    /// 构造指定模式、强调色与窗口材质的主题状态。
    pub(crate) fn with_backdrop(
        mode: SilexThemeMode,
        accent: AccentId,
        backdrop: WindowBackdropMode,
        backdrop_opacity: f32,
    ) -> Self {
        let palette = accent.palette();
        let opacity = backdrop_opacity.clamp(0.20, 0.95);
        let tokens = ThemeTokens::build(mode, palette).with_backdrop(backdrop, opacity);
        Self {
            mode,
            accent,
            backdrop,
            backdrop_opacity: opacity,
            palette,
            tokens,
        }
    }

    /// 初始化 Silex 主题并同步至 `gpui-kit` 全局 `Theme`。
    #[allow(dead_code)]
    pub(crate) fn init(cx: &mut App, mode: SilexThemeMode, accent: AccentId) {
        Self::apply_full(
            cx,
            mode,
            accent,
            WindowBackdropMode::Opaque,
            DEFAULT_BACKDROP_OPACITY,
        );
    }

    /// 根据持久化 [`ThemeConfig`] 初始化 Silex 主题并同步至 `gpui-kit` 全局 `Theme`。
    pub(crate) fn init_from_config(cx: &mut App, cfg: &ThemeConfig) {
        Self::apply_full(
            cx,
            SilexThemeMode::from_config(cfg.mode),
            AccentId::from_id(&cfg.accent),
            WindowBackdropMode::from_config(cfg.backdrop),
            cfg.clamped_opacity_f32(),
        );
    }

    /// 热切换主题模式或强调色，保留当前窗口材质并同步刷新所有已打开窗口。
    pub(crate) fn apply(cx: &mut App, mode: SilexThemeMode, accent: AccentId) {
        let cur = Self::current(cx);
        Self::apply_full(cx, mode, accent, cur.backdrop, cur.backdrop_opacity);
    }

    /// 热切换窗口级系统毛玻璃材质与不透明度。
    pub(crate) fn apply_backdrop(
        cx: &mut App,
        backdrop: WindowBackdropMode,
        backdrop_opacity: f32,
    ) {
        let cur = Self::current(cx);
        Self::apply_full(cx, cur.mode, cur.accent, backdrop, backdrop_opacity);
    }

    /// 应用完整主题状态并同步至 `gpui-kit` 全局 `Theme`。
    pub(crate) fn apply_full(
        cx: &mut App,
        mode: SilexThemeMode,
        accent: AccentId,
        backdrop: WindowBackdropMode,
        backdrop_opacity: f32,
    ) {
        let state = Self::with_backdrop(mode, accent, backdrop, backdrop_opacity);
        cx.set_global(state);

        // 先切换 gpui-kit 基底模式，再通过二次 Theme::update 注入 Silex 语义色，
        // 避免模式切换回调覆盖自定义色彩（见 gpui-component Theme::update 文档）。
        Theme::change(mode.to_gpui_mode(), None, cx);
        let t = state.tokens;
        Theme::update(cx, |theme| {
            theme.radius = LayoutTokens::radius_sm();
            theme.radius_lg = LayoutTokens::radius_card();
            theme.focus_ring = false;
            #[cfg(target_os = "windows")]
            {
                theme.font_family = "Microsoft YaHei UI".into();
                theme.mono_font_family = "Cascadia Mono".into();
            }
            #[cfg(not(target_os = "windows"))]
            {
                theme.font_family = "sans-serif".into();
                theme.mono_font_family = "monospace".into();
            }

            let c = &mut theme.colors;
            c.background = t.bg_window;
            c.foreground = t.text_primary;
            c.border = t.border_card;
            c.ring = t.accent;
            c.caret = t.accent;
            c.selection = t.accent_soft;

            c.primary = t.accent;
            c.primary_hover = t.accent_hover;
            c.primary_active = t.accent_active;
            c.primary_foreground = t.accent_fg;

            c.button_primary = t.accent;
            c.button_primary_hover = t.accent_hover;
            c.button_primary_active = t.accent_active;
            c.button_primary_foreground = t.accent_fg;

            c.secondary = t.surface_card_elevated;
            c.secondary_hover = t.surface_card_hover;
            c.secondary_active = t.surface_pill_active;
            c.secondary_foreground = t.text_primary;

            c.button = t.surface_card_elevated;
            c.button_hover = t.surface_card_hover;
            c.button_active = t.surface_pill_active;
            c.button_foreground = t.text_primary;

            c.muted = t.surface_item;
            c.muted_foreground = t.text_muted;
            c.input = t.border_card;
            c.popover = t.surface_modal;
            c.popover_foreground = t.text_primary;
            c.accent = t.surface_item_hover;
            c.accent_foreground = t.text_strong;

            c.success = t.status_success;
            c.warning = t.status_warning;
            c.danger = t.status_danger_solid;
            c.danger_foreground = t.accent_fg;
            c.info = t.status_info;

            c.progress_bar = t.accent;
            c.slider_bar = t.accent;
            c.slider_thumb = t.text_strong;

            c.sidebar = t.bg_header;
            c.sidebar_border = t.border_subtle;
            c.sidebar_foreground = t.text_secondary;
            c.sidebar_accent = t.surface_item_hover;
            c.sidebar_accent_foreground = t.text_strong;
            c.sidebar_primary = t.accent;
            c.sidebar_primary_foreground = t.accent_fg;
        });
    }

    /// 读取当前全局主题状态，若尚未初始化则回落至默认暗色矿石天蓝。
    #[allow(dead_code)]
    pub(crate) fn current(cx: &App) -> Self {
        cx.try_global::<Self>()
            .copied()
            .unwrap_or_else(|| Self::new(SilexThemeMode::Dark, AccentId::Sky))
    }

    /// 快捷获取当前全量语义化 Token。
    #[allow(dead_code)]
    pub(crate) fn tokens(cx: &App) -> ThemeTokens {
        Self::current(cx).tokens
    }

    /// 快捷返回当前主题的卡片投影。
    #[allow(dead_code)]
    pub(crate) fn shadow_card(&self) -> Vec<BoxShadow> {
        self.tokens.shadow_card()
    }

    /// 快捷返回当前主题的窗口/弹窗投影。
    #[allow(dead_code)]
    pub(crate) fn shadow_window(&self) -> Vec<BoxShadow> {
        self.tokens.shadow_window()
    }

    /// 快捷返回当前主题的浮层投影。
    #[allow(dead_code)]
    pub(crate) fn shadow_popover(&self) -> Vec<BoxShadow> {
        self.tokens.shadow_popover()
    }

    /// 快捷返回当前主题的主按钮强调色微光投影。
    #[allow(dead_code)]
    pub(crate) fn shadow_button_glow(&self) -> Vec<BoxShadow> {
        self.tokens.shadow_button_glow()
    }
}

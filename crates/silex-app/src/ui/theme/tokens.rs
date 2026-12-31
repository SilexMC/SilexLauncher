//! SilexLauncher 原创“燧石极简（Flint & Slate）”语义化 Design Token。
//!
//! 1:1 映射自冻结原型 `DesignPrototype/src/theme/tokens.css`，严格使用 GPUI 原生纯色与 RGBA。

use gpui_kit::{App, BoxShadow, Hsla, Pixels, Size, point, px, size};

use crate::ui::theme::palettes::{AccentPalette, SilexThemeMode, WindowBackdropMode, hex, rgba_u8};

/// 自适应窗口尺寸计算结果（逻辑像素）。
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct ResolvedWindowSize {
    /// 推荐初始窗口尺寸。
    pub(crate) initial: Size<Pixels>,
    /// 生效的窗口最小尺寸（不会超出当前显示器可见工作区）。
    pub(crate) min: Size<Pixels>,
}

/// 布局尺度与圆角阶梯常量。
pub(crate) struct LayoutTokens;

impl LayoutTokens {
    /// 默认主窗口目标宽度（px，较小或高缩放屏幕上按可见工作区自适应收缩）。
    pub(crate) const WINDOW_W: f32 = 960.0;
    /// 默认主窗口目标高度（px，较小或高缩放屏幕上按可见工作区自适应收缩）。
    pub(crate) const WINDOW_H: f32 = 640.0;
    /// 主窗口最小宽度（px）。
    pub(crate) const WINDOW_MIN_W: f32 = 820.0;
    /// 主窗口最小高度（px）。
    pub(crate) const WINDOW_MIN_H: f32 = 540.0;
    /// 初始窗口占当前显示器可见工作区宽度的最大比例。
    const WINDOW_MAX_WORK_AREA_W_RATIO: f32 = 0.72;
    /// 初始窗口占当前显示器可见工作区高度的最大比例。
    const WINDOW_MAX_WORK_AREA_H_RATIO: f32 = 0.74;
    /// 极小屏幕下的工作区安全留边（px）。
    const WINDOW_WORK_AREA_MARGIN: f32 = 24.0;
    /// 顶部一体化胶囊导航栏高度（px）。
    pub(crate) const HEADER_H: f32 = 56.0;
    /// 下载页与设置页左侧极简窄栏宽度（px）。
    pub(crate) const SIDEBAR_W: f32 = 192.0;
    /// 顶栏账号浮层小菜单宽度（px）。
    pub(crate) const ACCOUNT_POPOVER_W: f32 = 244.0;
    /// 页面主体内边距（px）。
    pub(crate) const PAGE_PADDING: f32 = 24.0;
    /// 设置页内容流最大宽度（px）。
    pub(crate) const SETTINGS_MAX_W: f32 = 840.0;

    /// 小元件与像素图标圆角（6px）。
    pub(crate) const RADIUS_XS: f32 = 6.0;
    /// 按钮与输入框圆角（8px）。
    pub(crate) const RADIUS_SM: f32 = 8.0;
    /// 通用卡片与窗口圆角（12px）。
    pub(crate) const RADIUS_CARD: f32 = 12.0;
    /// 主启动舞台大卡与弹窗圆角（14px）。
    pub(crate) const RADIUS_HERO: f32 = 14.0;
    /// 导航与徽章全胶囊圆角（999px）。
    pub(crate) const RADIUS_PILL: f32 = 999.0;

    /// 返回 `Pixels` 类型的通用小圆角。
    #[inline]
    pub(crate) fn radius_xs() -> Pixels {
        px(Self::RADIUS_XS)
    }

    /// 返回 `Pixels` 类型的控件圆角。
    #[inline]
    pub(crate) fn radius_sm() -> Pixels {
        px(Self::RADIUS_SM)
    }

    /// 返回 `Pixels` 类型的通用卡片圆角。
    #[inline]
    pub(crate) fn radius_card() -> Pixels {
        px(Self::RADIUS_CARD)
    }

    /// 返回 `Pixels` 类型的大卡/弹窗圆角。
    #[inline]
    pub(crate) fn radius_hero() -> Pixels {
        px(Self::RADIUS_HERO)
    }

    /// 返回 `Pixels` 类型的胶囊圆角。
    #[inline]
    pub(crate) fn radius_pill() -> Pixels {
        px(Self::RADIUS_PILL)
    }

    /// 根据显示器逻辑可见工作区自适应计算初始窗口与最小窗口尺寸。
    ///
    /// 在 1920x1080 配合 125%/150% DPI 缩放等逻辑工作区较紧凑的屏幕上，按比例等比收缩
    /// 初始窗口尺寸至工作区舒适占比内，避免启动后窗口几乎铺满屏幕；在极小屏幕上同步钳制
    /// 最小尺寸以防越界。
    pub(crate) fn resolve_window_size(
        preferred: (f32, f32),
        min_size: (f32, f32),
        visible_area: Option<(f32, f32)>,
    ) -> ResolvedWindowSize {
        let (pref_w, pref_h) = (preferred.0.max(1.0), preferred.1.max(1.0));
        let (min_w, min_h) = (min_size.0.clamp(1.0, pref_w), min_size.1.clamp(1.0, pref_h));

        let Some((avail_w, avail_h)) = visible_area.filter(|(w, h)| *w > 0.0 && *h > 0.0) else {
            return ResolvedWindowSize {
                initial: size(px(pref_w.round()), px(pref_h.round())),
                min: size(px(min_w.round()), px(min_h.round())),
            };
        };

        let safe_w = (avail_w - Self::WINDOW_WORK_AREA_MARGIN)
            .max(1.0)
            .min(avail_w)
            .floor();
        let safe_h = (avail_h - Self::WINDOW_WORK_AREA_MARGIN)
            .max(1.0)
            .min(avail_h)
            .floor();

        let eff_min_w = min_w.min(safe_w).round();
        let eff_min_h = min_h.min(safe_h).round();

        let cap_w = avail_w * Self::WINDOW_MAX_WORK_AREA_W_RATIO;
        let cap_h = avail_h * Self::WINDOW_MAX_WORK_AREA_H_RATIO;
        let scale = (cap_w / pref_w).min(cap_h / pref_h).min(1.0);

        let init_w = (pref_w * scale).round().clamp(eff_min_w, safe_w);
        let init_h = (pref_h * scale).round().clamp(eff_min_h, safe_h);

        ResolvedWindowSize {
            initial: size(px(init_w), px(init_h)),
            min: size(px(eff_min_w), px(eff_min_h)),
        }
    }

    /// 按主显示器当前逻辑可见工作区计算自适应窗口尺寸。
    pub(crate) fn resolve_window_size_for_primary_display(
        preferred: (f32, f32),
        min_size: (f32, f32),
        cx: &App,
    ) -> ResolvedWindowSize {
        let visible_area = cx.primary_display().map(|display| {
            let bounds = display.visible_bounds();
            (f32::from(bounds.size.width), f32::from(bounds.size.height))
        });
        Self::resolve_window_size(preferred, min_size, visible_area)
    }
}

/// 运行时解析后的全量语义化色彩 Token。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ThemeTokens {
    /// 当前明暗模式（用于暗/亮双模投影与对比度计算）。
    pub(crate) mode: SilexThemeMode,
    /// 桌面外围基底色。
    pub(crate) bg_desktop: Hsla,
    /// 主窗口基底色。
    pub bg_window: Hsla,
    /// 内容区画布底色。
    pub(crate) bg_canvas: Hsla,
    /// 顶部一体化导航栏底色。
    pub(crate) bg_header: Hsla,
    /// 次级基底色。
    pub(crate) bg_base: Hsla,

    /// 通用卡片背景色。
    pub surface_card: Hsla,
    /// 抬升卡片/浮层表面色。
    pub(crate) surface_card_elevated: Hsla,
    /// 卡片悬停表面色。
    pub(crate) surface_card_hover: Hsla,
    /// 列表项常态底色。
    pub(crate) surface_item: Hsla,
    /// 列表项悬停底色。
    pub(crate) surface_item_hover: Hsla,
    /// 胶囊导航轨道底色。
    pub(crate) surface_pill_track: Hsla,
    /// 胶囊导航激活项底色。
    pub(crate) surface_pill_active: Hsla,
    /// 输入框常态底色。
    pub(crate) surface_input: Hsla,
    /// 输入框聚焦底色。
    pub(crate) surface_input_focus: Hsla,

    /// 模态弹窗表面色。
    pub(crate) surface_modal: Hsla,
    /// 模态遮罩底色。
    pub(crate) surface_scrim: Hsla,
    /// 独立日志窗口外壳底色。
    pub(crate) surface_log_window: Hsla,
    /// 独立日志窗口终端主体底色。
    pub(crate) surface_log_body: Hsla,

    /// 极细分割线边框。
    pub(crate) border_subtle: Hsla,
    /// 通用卡片 1px 描边。
    pub(crate) border_card: Hsla,
    /// 强调/聚焦态边框。
    pub(crate) border_strong: Hsla,
    /// 窗口外描边。
    pub(crate) border_window: Hsla,

    /// 标题与最高对比度文字。
    pub text_strong: Hsla,
    /// 正文主文字。
    pub(crate) text_primary: Hsla,
    /// 副标题与辅助说明文字。
    pub(crate) text_secondary: Hsla,
    /// 弱化提示与占位文字。
    pub(crate) text_muted: Hsla,
    /// 极弱化元信息文字。
    pub(crate) text_subtle: Hsla,

    /// 成功状态前景色。
    pub status_success: Hsla,
    /// 成功状态浅底色。
    pub(crate) status_success_bg: Hsla,
    /// 警告状态前景色。
    pub status_warning: Hsla,
    /// 警告状态浅底色。
    pub(crate) status_warning_bg: Hsla,
    /// 危险状态前景色。
    pub status_danger: Hsla,
    /// 危险实心按钮底色。
    pub(crate) status_danger_solid: Hsla,
    /// 危险状态浅底色。
    pub(crate) status_danger_bg: Hsla,
    /// 信息状态前景色。
    pub(crate) status_info: Hsla,
    /// 信息状态浅底色。
    pub(crate) status_info_bg: Hsla,

    /// 当前强调色主色。
    pub accent: Hsla,
    /// 当前强调色悬停色。
    pub(crate) accent_hover: Hsla,
    /// 当前强调色按压色。
    pub(crate) accent_active: Hsla,
    /// 当前强调色浅透明底。
    pub(crate) accent_soft: Hsla,
    /// 当前强调色微光色。
    pub(crate) accent_glow: Hsla,
    /// 强调色上的前景文字色。
    pub(crate) accent_fg: Hsla,
}

impl ThemeTokens {
    /// 根据明暗模式与强调色板生成完整 Token 集。
    pub fn build(mode: SilexThemeMode, palette: AccentPalette) -> Self {
        match mode {
            SilexThemeMode::Dark => Self::dark(palette),
            SilexThemeMode::Light => Self::light(palette),
        }
    }

    /// 当启用窗口级系统毛玻璃时，按背景不透明度调整基底与表面色透明度。
    pub(crate) fn with_backdrop(mut self, backdrop: WindowBackdropMode, opacity: f32) -> Self {
        if !backdrop.is_translucent() {
            return self;
        }
        let op = opacity.clamp(0.20, 0.95);
        self.bg_window = gpui_kit::transparent_black();
        self.bg_header = self.bg_header.opacity((op + 0.06).clamp(0.20, 0.96));
        self.bg_canvas = self.bg_canvas.opacity(op);
        self.surface_card = self.surface_card.opacity((op + 0.14).clamp(0.50, 0.96));
        self.surface_card_elevated = self
            .surface_card_elevated
            .opacity((op + 0.16).clamp(0.55, 0.97));
        self.surface_card_hover = self
            .surface_card_hover
            .opacity((op + 0.18).clamp(0.58, 0.98));
        self.surface_pill_track = self
            .surface_pill_track
            .opacity((op + 0.08).clamp(0.45, 0.95));
        self.surface_pill_active = self
            .surface_pill_active
            .opacity((op + 0.16).clamp(0.60, 0.98));
        self
    }

    /// 构造暗色主题（深黑曜石板岩）Token。
    fn dark(palette: AccentPalette) -> Self {
        Self {
            mode: SilexThemeMode::Dark,
            bg_desktop: hex(0x080A0E),
            bg_window: hex(0x0F1117),
            bg_canvas: hex(0x13161F),
            bg_header: hex(0x10131A),
            bg_base: hex(0x1B202B),

            surface_card: hex(0x181C26),
            surface_card_elevated: hex(0x1E2330),
            surface_card_hover: hex(0x222836),
            surface_item: rgba_u8(255, 255, 255, 0.045),
            surface_item_hover: rgba_u8(255, 255, 255, 0.085),
            surface_pill_track: hex(0x0B0D12),
            surface_pill_active: hex(0x202634),
            surface_input: hex(0x11141C),
            surface_input_focus: hex(0x161A24),

            surface_modal: hex(0x191D28),
            surface_scrim: rgba_u8(4, 6, 10, 0.68),
            surface_log_window: hex(0x11141B),
            surface_log_body: hex(0x0C0E14),

            border_subtle: rgba_u8(255, 255, 255, 0.075),
            border_card: rgba_u8(255, 255, 255, 0.095),
            border_strong: rgba_u8(255, 255, 255, 0.16),
            border_window: rgba_u8(255, 255, 255, 0.11),

            text_strong: hex(0xF8FAFC),
            text_primary: hex(0xE2E8F0),
            text_secondary: hex(0x94A3B8),
            text_muted: hex(0x64748B),
            text_subtle: hex(0x475569),

            status_success: hex(0x34D399),
            status_success_bg: rgba_u8(52, 211, 153, 0.12),
            status_warning: hex(0xFBBF24),
            status_warning_bg: rgba_u8(251, 191, 36, 0.13),
            status_danger: hex(0xF87171),
            status_danger_solid: hex(0x9E4747),
            status_danger_bg: rgba_u8(239, 68, 68, 0.13),
            status_info: hex(0x38BDF8),
            status_info_bg: rgba_u8(56, 189, 248, 0.13),

            accent: palette.main,
            accent_hover: palette.hover,
            accent_active: palette.active,
            accent_soft: palette.soft,
            accent_glow: palette.glow,
            accent_fg: palette.fg,
        }
    }

    /// 构造亮色主题 Token（校准边框与状态色高对比度）。
    fn light(palette: AccentPalette) -> Self {
        Self {
            mode: SilexThemeMode::Light,
            bg_desktop: hex(0xDDE2EA),
            bg_window: hex(0xF1F4F8),
            bg_canvas: hex(0xF6F8FB),
            bg_header: hex(0xFFFFFF),
            bg_base: hex(0xE9EEF5),

            surface_card: hex(0xFFFFFF),
            surface_card_elevated: hex(0xFFFFFF),
            surface_card_hover: hex(0xF8FAFC),
            surface_item: rgba_u8(15, 23, 42, 0.04),
            surface_item_hover: rgba_u8(15, 23, 42, 0.075),
            surface_pill_track: hex(0xEEF2F6),
            surface_pill_active: hex(0xFFFFFF),
            surface_input: hex(0xF8FAFC),
            surface_input_focus: hex(0xFFFFFF),

            surface_modal: hex(0xFFFFFF),
            surface_scrim: rgba_u8(15, 23, 42, 0.35),
            surface_log_window: hex(0xF8FAFC),
            surface_log_body: hex(0xFFFFFF),

            border_subtle: rgba_u8(15, 23, 42, 0.075),
            border_card: rgba_u8(15, 23, 42, 0.095),
            border_strong: rgba_u8(15, 23, 42, 0.18),
            border_window: rgba_u8(15, 23, 42, 0.13),

            text_strong: hex(0x0F172A),
            text_primary: hex(0x1E293B),
            text_secondary: hex(0x475569),
            text_muted: hex(0x64748B),
            text_subtle: hex(0x94A3B8),

            status_success: hex(0x059669),
            status_success_bg: rgba_u8(5, 150, 105, 0.11),
            status_warning: hex(0xD97706),
            status_warning_bg: rgba_u8(217, 119, 6, 0.12),
            status_danger: hex(0xDC2626),
            status_danger_solid: hex(0xDC2626),
            status_danger_bg: rgba_u8(220, 38, 38, 0.10),
            status_info: hex(0x0284C7),
            status_info_bg: rgba_u8(2, 132, 199, 0.10),

            accent: palette.main,
            accent_hover: palette.hover,
            accent_active: palette.active,
            accent_soft: palette.soft,
            accent_glow: palette.glow,
            accent_fg: palette.fg,
        }
    }

    /// 通用卡片投影（1:1 对齐原型 `--shadow-card`）。
    pub(crate) fn shadow_card(&self) -> Vec<BoxShadow> {
        let (offset_y, blur, color) = match self.mode {
            SilexThemeMode::Dark => (4.0, 18.0, rgba_u8(0, 0, 0, 0.22)),
            SilexThemeMode::Light => (2.0, 10.0, rgba_u8(15, 23, 42, 0.045)),
        };
        vec![BoxShadow {
            color,
            offset: point(px(0.0), px(offset_y)),
            blur_radius: px(blur),
            spread_radius: px(0.0),
            inset: false,
        }]
    }

    /// 窗口与模态弹窗投影（1:1 对齐原型 `--shadow-window`）。
    pub(crate) fn shadow_window(&self) -> Vec<BoxShadow> {
        let (offset_y, blur, color) = match self.mode {
            SilexThemeMode::Dark => (28.0, 70.0, rgba_u8(0, 0, 0, 0.62)),
            SilexThemeMode::Light => (22.0, 58.0, rgba_u8(15, 23, 42, 0.16)),
        };
        vec![BoxShadow {
            color,
            offset: point(px(0.0), px(offset_y)),
            blur_radius: px(blur),
            spread_radius: px(0.0),
            inset: false,
        }]
    }

    /// 浮层与下拉菜单投影（对齐原型浮层抬升层次）。
    pub(crate) fn shadow_popover(&self) -> Vec<BoxShadow> {
        let (offset_y, blur, color) = match self.mode {
            SilexThemeMode::Dark => (12.0, 32.0, rgba_u8(0, 0, 0, 0.45)),
            SilexThemeMode::Light => (10.0, 28.0, rgba_u8(15, 23, 42, 0.14)),
        };
        vec![BoxShadow {
            color,
            offset: point(px(0.0), px(offset_y)),
            blur_radius: px(blur),
            spread_radius: px(0.0),
            inset: false,
        }]
    }

    /// 主启动按钮微光投影（消费当前主题强调色 `accent_glow`）。
    pub(crate) fn shadow_button_glow(&self) -> Vec<BoxShadow> {
        let blur = match self.mode {
            SilexThemeMode::Dark => 20.0,
            SilexThemeMode::Light => 16.0,
        };
        vec![BoxShadow {
            color: self.accent_glow,
            offset: point(px(0.0), px(6.0)),
            blur_radius: px(blur),
            spread_radius: px(0.0),
            inset: false,
        }]
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/ui/tokens.rs"]
mod tests;

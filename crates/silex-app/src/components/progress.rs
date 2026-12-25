//! 进度条与三段式内存可视化条积木。
//!
//! 对应原型 `.progress-track` / `.progress-fill` 与 `.memory-widget`。

use gpui_kit::{
    App, ElementId, IntoElement, ParentElement, RenderOnce, SharedString, Styled, Window, div, px,
    relative,
};

use crate::components::motion::smooth_ratio;
use crate::theme::{LayoutTokens, SilexTheme};

/// 进度条填充色调。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[allow(dead_code)]
pub(crate) enum ProgressTone {
    /// 跟随当前强调色。
    #[default]
    Accent,
    /// 成功态绿松色。
    Success,
    /// 警告态琥珀色。
    Warning,
}

/// 6px 纤细全圆角任务进度条。
#[derive(IntoElement)]
#[allow(dead_code)]
pub(crate) struct ProgressBar {
    id: Option<ElementId>,
    ratio: f32,
    tone: ProgressTone,
    height_px: f32,
}

#[allow(dead_code)]
impl ProgressBar {
    /// 构造进度条，`ratio` 自动钳制在 `[0.0, 1.0]`。
    pub(crate) fn new(ratio: f32) -> Self {
        Self {
            id: None,
            ratio: ratio.clamp(0.0, 1.0),
            tone: ProgressTone::Accent,
            height_px: 6.0,
        }
    }

    /// 绑定稳定标识以启用弹簧平滑推进动画。
    pub(crate) fn id(mut self, id: impl Into<ElementId>) -> Self {
        self.id = Some(id.into());
        self
    }

    /// 设置填充色调。
    pub(crate) fn tone(mut self, tone: ProgressTone) -> Self {
        self.tone = tone;
        self
    }

    /// 自定义轨道高度（默认 6px）。
    pub(crate) fn height(mut self, height_px: f32) -> Self {
        self.height_px = height_px.max(2.0);
        self
    }
}

impl RenderOnce for ProgressBar {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let tokens = SilexTheme::tokens(cx);
        let fill_color = match self.tone {
            ProgressTone::Accent => tokens.accent,
            ProgressTone::Success => tokens.status_success,
            ProgressTone::Warning => tokens.status_warning,
        };
        let ratio = match self.id {
            Some(id) => smooth_ratio(id, self.ratio, window, cx),
            None => self.ratio,
        };

        div()
            .w_full()
            .h(px(self.height_px))
            .rounded(LayoutTokens::radius_pill())
            .bg(tokens.surface_item_hover)
            .overflow_hidden()
            .child(
                div()
                    .h_full()
                    .w(relative(ratio))
                    .rounded(LayoutTokens::radius_pill())
                    .bg(fill_color),
            )
    }
}

/// 三段式内存条各分段归一化占比。
#[derive(Debug, Clone, Copy, PartialEq)]
#[allow(dead_code)]
pub(crate) struct MemorySegments {
    /// 系统已用内存占比（0.0–1.0）。
    pub(crate) system_ratio: f32,
    /// 游戏拟分配内存占比（0.0–1.0）。
    pub(crate) game_ratio: f32,
    /// 剩余可用内存占比（0.0–1.0）。
    pub(crate) free_ratio: f32,
}

#[allow(dead_code)]
impl MemorySegments {
    /// 根据总内存、系统已用与游戏拟分配（单位 MB）计算三段安全占比。
    pub(crate) fn from_mb(total_mb: u64, system_used_mb: u64, game_allocated_mb: u64) -> Self {
        if total_mb == 0 {
            return Self {
                system_ratio: 0.0,
                game_ratio: 0.0,
                free_ratio: 1.0,
            };
        }
        let total = total_mb as f32;
        let system_ratio = (system_used_mb as f32 / total).clamp(0.0, 1.0);
        let remaining = (1.0 - system_ratio).max(0.0);
        let game_ratio = (game_allocated_mb as f32 / total).clamp(0.0, remaining);
        let free_ratio = (1.0 - system_ratio - game_ratio).max(0.0);
        Self {
            system_ratio,
            game_ratio,
            free_ratio,
        }
    }
}

/// 三段式内存可视化条（系统已用 / 游戏分配 / 剩余可用 + 图例标签）。
#[derive(IntoElement)]
#[allow(dead_code)]
pub(crate) struct MemoryBar {
    segments: MemorySegments,
    system_label: SharedString,
    game_label: SharedString,
    free_label: SharedString,
}

#[allow(dead_code)]
impl MemoryBar {
    /// 构造三段式内存条（展示文案由调用方通过 `t!` 注入）。
    pub(crate) fn new(
        segments: MemorySegments,
        system_label: impl Into<SharedString>,
        game_label: impl Into<SharedString>,
        free_label: impl Into<SharedString>,
    ) -> Self {
        Self {
            segments,
            system_label: system_label.into(),
            game_label: game_label.into(),
            free_label: free_label.into(),
        }
    }
}

impl RenderOnce for MemoryBar {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let tokens = SilexTheme::tokens(cx);
        let system_color = tokens.text_muted;
        let game_color = tokens.accent;
        let free_color = tokens.surface_item_hover;
        let system_ratio = smooth_ratio("memory-bar-system", self.segments.system_ratio, window, cx);
        let game_ratio = smooth_ratio("memory-bar-game", self.segments.game_ratio, window, cx);

        div()
            .flex()
            .flex_col()
            .gap(px(8.0))
            .w_full()
            .child(
                div()
                    .w_full()
                    .h(px(7.0))
                    .flex()
                    .flex_row()
                    .rounded(LayoutTokens::radius_pill())
                    .border_1()
                    .border_color(tokens.border_subtle)
                    .bg(free_color)
                    .overflow_hidden()
                    .child(
                        div()
                            .h_full()
                            .w(relative(system_ratio))
                            .bg(system_color),
                    )
                    .child(
                        div()
                            .h_full()
                            .w(relative(game_ratio))
                            .bg(game_color),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .items_center()
                    .gap_x(px(12.0))
                    .gap_y(px(4.0))
                    .child(legend_item(
                        system_color,
                        self.system_label,
                        tokens.text_secondary,
                    ))
                    .child(legend_item(
                        game_color,
                        self.game_label,
                        tokens.text_secondary,
                    ))
                    .child(legend_item(
                        free_color,
                        self.free_label,
                        tokens.text_secondary,
                    )),
            )
    }
}

#[allow(dead_code)]
fn legend_item(
    dot_color: gpui_kit::Hsla,
    label: SharedString,
    text_color: gpui_kit::Hsla,
) -> impl IntoElement {
    div()
        .flex()
        .flex_row()
        .flex_shrink_0()
        .items_center()
        .gap(px(5.0))
        .text_size(px(11.5))
        .text_color(text_color)
        .child(
            div()
                .size(px(7.0))
                .flex_shrink_0()
                .rounded(LayoutTokens::radius_pill())
                .bg(dot_color),
        )
        .child(label)
}

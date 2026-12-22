//! 状态徽章、分色内联提示条与空状态占位积木。
//!
//! 对应原型 `.pill-badge`、`.inline-hint` 以及列表空态/错误反馈视图。

use gpui_kit::assets::IconName;
use gpui_kit::component::Icon;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, FontWeight, Hsla, IntoElement, ParentElement, RenderOnce, SharedString,
    Styled, Window, div, px,
};

use crate::theme::{LayoutTokens, SilexTheme, ThemeTokens};

/// 统一语义色调枚举。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[allow(dead_code)]
pub(crate) enum Tone {
    /// 中性灰。
    #[default]
    Neutral,
    /// 当前主题强调色。
    Accent,
    /// 成功绿。
    Success,
    /// 警告琥珀。
    Warning,
    /// 危险红。
    Danger,
    /// 信息天蓝。
    Info,
}

#[allow(dead_code)]
impl Tone {
    /// 解析该色调在当前主题下的前景色与浅底色。
    pub(crate) fn colors(self, tokens: &ThemeTokens) -> (Hsla, Hsla) {
        match self {
            Self::Neutral => (tokens.text_secondary, tokens.surface_item_hover),
            Self::Accent => (tokens.accent, tokens.accent_soft),
            Self::Success => (tokens.status_success, tokens.status_success_bg),
            Self::Warning => (tokens.status_warning, tokens.status_warning_bg),
            Self::Danger => (tokens.status_danger, tokens.status_danger_bg),
            Self::Info => (tokens.status_info, tokens.status_info_bg),
        }
    }

    fn icon(self) -> IconName {
        match self {
            Self::Neutral | Self::Accent | Self::Info => IconName::Info,
            Self::Success => IconName::CircleCheck,
            Self::Warning => IconName::TriangleAlert,
            Self::Danger => IconName::CircleAlert,
        }
    }
}

/// 胶囊状态徽章（对应原型 `.pill-badge`）。
#[derive(IntoElement)]
#[allow(dead_code)]
pub(crate) struct StatusBadge {
    label: SharedString,
    tone: Tone,
    show_dot: bool,
}

#[allow(dead_code)]
impl StatusBadge {
    /// 构造中性胶囊徽章。
    pub(crate) fn new(label: impl Into<SharedString>) -> Self {
        Self {
            label: label.into(),
            tone: Tone::Neutral,
            show_dot: false,
        }
    }

    /// 设置语义色调。
    pub(crate) fn tone(mut self, tone: Tone) -> Self {
        self.tone = tone;
        self
    }

    /// 在文案前显示微光状态圆点。
    pub(crate) fn with_dot(mut self) -> Self {
        self.show_dot = true;
        self
    }
}

impl RenderOnce for StatusBadge {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let tokens = SilexTheme::tokens(cx);
        let (fg, bg) = self.tone.colors(&tokens);

        div()
            .flex()
            .flex_row()
            .flex_shrink_0()
            .items_center()
            .gap(px(5.0))
            .px(px(9.0))
            .py(px(2.0))
            .rounded(LayoutTokens::radius_pill())
            .bg(bg)
            .text_size(px(11.0))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(fg)
            .when(self.show_dot, |el| {
                el.child(
                    div()
                        .size(px(6.0))
                        .rounded(LayoutTokens::radius_pill())
                        .bg(fg),
                )
            })
            .child(self.label)
    }
}

/// 分色内联提示条（用于页面内的状态告知或错误引导）。
#[derive(IntoElement)]
#[allow(dead_code)]
pub(crate) struct InlineHint {
    tone: Tone,
    message: SharedString,
}

#[allow(dead_code)]
impl InlineHint {
    /// 构造内联提示条。
    pub(crate) fn new(tone: Tone, message: impl Into<SharedString>) -> Self {
        Self {
            tone,
            message: message.into(),
        }
    }
}

impl RenderOnce for InlineHint {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let tokens = SilexTheme::tokens(cx);
        let (fg, bg) = self.tone.colors(&tokens);

        div()
            .w_full()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(8.0))
            .px(px(12.0))
            .py(px(9.0))
            .rounded(LayoutTokens::radius_sm())
            .bg(bg)
            .border_1()
            .border_color(fg.opacity(0.28))
            .text_size(px(12.5))
            .text_color(fg)
            .child(Icon::new(self.tone.icon()).size(px(15.0)).text_color(fg))
            .child(div().flex_1().min_w_0().child(self.message))
    }
}

/// 居中空状态 / 占位提示卡片。
#[derive(IntoElement)]
#[allow(dead_code)]
pub(crate) struct EmptyState {
    icon: IconName,
    title: SharedString,
    description: Option<SharedString>,
    action: Option<AnyElement>,
}

#[allow(dead_code)]
impl EmptyState {
    /// 构造空状态占位视图。
    pub(crate) fn new(icon: IconName, title: impl Into<SharedString>) -> Self {
        Self {
            icon,
            title: title.into(),
            description: None,
            action: None,
        }
    }

    /// 补充简短说明文案。
    pub(crate) fn description(mut self, text: impl Into<SharedString>) -> Self {
        self.description = Some(text.into());
        self
    }

    /// 附加底部主操作元件（例如“安装新版本”或“重试”按钮）。
    pub(crate) fn action(mut self, element: impl IntoElement) -> Self {
        self.action = Some(element.into_any_element());
        self
    }
}

impl RenderOnce for EmptyState {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let tokens = SilexTheme::tokens(cx);

        div()
            .w_full()
            .py(px(36.0))
            .px(px(24.0))
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(px(10.0))
            .rounded(LayoutTokens::radius_card())
            .bg(tokens.surface_card)
            .border_1()
            .border_color(tokens.border_subtle)
            .child(
                div()
                    .size(px(40.0))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(LayoutTokens::radius_card())
                    .bg(tokens.surface_item)
                    .child(
                        Icon::new(self.icon)
                            .size(px(20.0))
                            .text_color(tokens.text_muted),
                    ),
            )
            .child(
                div()
                    .text_size(px(14.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(tokens.text_strong)
                    .child(self.title),
            )
            .when_some(self.description, |col, desc| {
                col.child(
                    div()
                        .max_w(px(380.0))
                        .text_size(px(12.5))
                        .text_color(tokens.text_secondary)
                        .child(desc),
                )
            })
            .when_some(self.action, |col, action| {
                col.child(div().pt(px(4.0)).child(action))
            })
    }
}

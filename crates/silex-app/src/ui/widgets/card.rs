//! 通用精致表面卡片容器（`SectionCard`）。
//!
//! 对应原型 `.section-card`：提供清晰的表面层级、`1px` 细腻描边、
//! 标准圆角阶梯及可选的标题栏。

use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, FontWeight, IntoElement, ParentElement, RenderOnce, SharedString, Styled,
    Window, div, px,
};

use crate::ui::theme::{LayoutTokens, SilexTheme};

/// 通用表面卡片容器。
#[derive(IntoElement)]
pub(crate) struct SectionCard {
    title: Option<SharedString>,
    subtitle: Option<SharedString>,
    children: Vec<AnyElement>,
}

impl SectionCard {
    /// 创建一个标准表面卡片。
    pub(crate) fn new() -> Self {
        Self {
            title: None,
            subtitle: None,
            children: Vec::new(),
        }
    }

    /// 设置卡片标题。
    pub(crate) fn title(mut self, title: impl Into<SharedString>) -> Self {
        self.title = Some(title.into());
        self
    }

    /// 设置卡片简短副标题（面向玩家保持简洁）。
    pub(crate) fn subtitle(mut self, subtitle: impl Into<SharedString>) -> Self {
        self.subtitle = Some(subtitle.into());
        self
    }

    /// 追加单个子元素。
    pub(crate) fn child(mut self, child: impl IntoElement) -> Self {
        self.children.push(child.into_any_element());
        self
    }
}

impl Default for SectionCard {
    fn default() -> Self {
        Self::new()
    }
}

impl RenderOnce for SectionCard {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let tokens = SilexTheme::tokens(cx);
        let has_header = self.title.is_some() || self.subtitle.is_some();

        div()
            .flex()
            .flex_col()
            .gap(px(12.0))
            .px(px(18.0))
            .py(px(16.0))
            .bg(tokens.surface_card)
            .border_1()
            .border_color(tokens.border_card)
            .rounded(LayoutTokens::radius_card())
            .when(has_header, |this| {
                this.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(2.0))
                        .min_w_0()
                        .when_some(self.title, |col, title| {
                            col.child(
                                div()
                                    .text_size(px(14.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(tokens.text_strong)
                                    .child(title),
                            )
                        })
                        .when_some(self.subtitle, |col, subtitle| {
                            col.child(
                                div()
                                    .text_size(px(12.0))
                                    .text_color(tokens.text_secondary)
                                    .child(subtitle),
                            )
                        }),
                )
            })
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(10.0))
                    .children(self.children),
            )
    }
}

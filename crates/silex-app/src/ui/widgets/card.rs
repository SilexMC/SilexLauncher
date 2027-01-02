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
    children: Vec<AnyElement>,
}

impl SectionCard {
    /// 创建一个标准表面卡片。
    pub(crate) fn new() -> Self {
        Self {
            title: None,
            children: Vec::new(),
        }
    }

    /// 设置卡片标题。
    pub(crate) fn title(mut self, title: impl Into<SharedString>) -> Self {
        self.title = Some(title.into());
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
            .when_some(self.title, |this, title| {
                this.child(
                    div()
                        .min_w_0()
                        .text_size(px(14.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(tokens.text_strong)
                        .child(title),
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

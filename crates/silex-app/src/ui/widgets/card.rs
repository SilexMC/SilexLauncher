//! 通用精致表面卡片容器（`SectionCard`）。
//!
//! 对应原型 `.section-card` 与 `.hero-stage-card`：提供清晰的表面层级、
//! `1px` 细腻描边、标准圆角阶梯及可选的标题栏与右侧操作槽位。

use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, FontWeight, IntoElement, ParentElement, RenderOnce, SharedString, Styled,
    Window, div, px,
};

use crate::ui::theme::{LayoutTokens, SilexTheme};

/// 通用表面卡片容器。
#[derive(IntoElement)]
#[allow(dead_code)]
pub(crate) struct SectionCard {
    title: Option<SharedString>,
    subtitle: Option<SharedString>,
    header_right: Option<AnyElement>,
    hero: bool,
    elevated: bool,
    children: Vec<AnyElement>,
}

#[allow(dead_code)]
impl SectionCard {
    /// 创建一个标准表面卡片。
    pub(crate) fn new() -> Self {
        Self {
            title: None,
            subtitle: None,
            header_right: None,
            hero: false,
            elevated: false,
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

    /// 设置标题栏右侧自定义操作元件（例如徽章或快捷按钮）。
    pub(crate) fn header_right(mut self, element: impl IntoElement) -> Self {
        self.header_right = Some(element.into_any_element());
        self
    }

    /// 切换为主启动台大卡样式（圆角 14px，内边距更舒展）。
    pub(crate) fn hero(mut self) -> Self {
        self.hero = true;
        self
    }

    /// 使用抬升表面色（适合二级面板或嵌套信息岛）。
    pub(crate) fn elevated(mut self) -> Self {
        self.elevated = true;
        self
    }

    /// 追加单个子元素。
    pub(crate) fn child(mut self, child: impl IntoElement) -> Self {
        self.children.push(child.into_any_element());
        self
    }

    /// 批量追加多个子元素。
    pub(crate) fn children<I, E>(mut self, children: I) -> Self
    where
        I: IntoIterator<Item = E>,
        E: IntoElement,
    {
        for child in children {
            self.children.push(child.into_any_element());
        }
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
        let bg = if self.elevated {
            tokens.surface_card_elevated
        } else {
            tokens.surface_card
        };
        let radius = if self.hero {
            LayoutTokens::radius_hero()
        } else {
            LayoutTokens::radius_card()
        };
        let pad_x = if self.hero { px(24.0) } else { px(18.0) };
        let pad_y = if self.hero { px(22.0) } else { px(16.0) };
        let has_header =
            self.title.is_some() || self.subtitle.is_some() || self.header_right.is_some();

        div()
            .flex()
            .flex_col()
            .gap(px(12.0))
            .px(pad_x)
            .py(pad_y)
            .bg(bg)
            .border_1()
            .border_color(tokens.border_card)
            .rounded(radius)
            .when(has_header, |this| {
                this.child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap(px(12.0))
                        .child(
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
                        .when_some(self.header_right, |row, right| row.child(right)),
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

//! 顶部与水平导航积木：顶栏分段胶囊轨道（`TopNavTrack`）与水平子标签栏（`SubTabBar`）。
//!
//! 对应原型 `.top-nav-track` 与 `.sub-tab-bar`。

use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::Icon;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, ClickEvent, ElementId, FontWeight, InteractiveElement, IntoElement, ParentElement,
    RenderOnce, SharedString, StatefulInteractiveElement, Styled, Window, div, px,
};

use crate::theme::{LayoutTokens, SilexTheme, ThemeTokens};

type ClickHandler = Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

/// 顶栏分段胶囊导航单项（纯净二字标签，严禁在此叠加角标）。
#[allow(dead_code)]
pub(crate) struct PillNavItem {
    id: ElementId,
    label: SharedString,
    active: bool,
    on_click: Option<ClickHandler>,
}

#[allow(dead_code)]
impl PillNavItem {
    /// 构造顶栏胶囊导航项。
    pub(crate) fn new(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            active: false,
            on_click: None,
        }
    }

    /// 标记当前项是否为激活态。
    pub(crate) fn active(mut self, active: bool) -> Self {
        self.active = active;
        self
    }

    /// 绑定点击切换回调。
    pub(crate) fn on_click(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_click = Some(Rc::new(handler));
        self
    }
}

/// 顶栏视觉居中分段胶囊导航轨道。
#[derive(IntoElement)]
#[allow(dead_code)]
pub(crate) struct TopNavTrack {
    items: Vec<PillNavItem>,
}

#[allow(dead_code)]
impl TopNavTrack {
    /// 构造顶栏胶囊轨道。
    pub(crate) fn new(items: Vec<PillNavItem>) -> Self {
        Self { items }
    }
}

impl RenderOnce for TopNavTrack {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let tokens = SilexTheme::tokens(cx);

        div()
            .flex()
            .flex_row()
            .flex_shrink_0()
            .items_center()
            .gap(px(4.0))
            .p(px(4.0))
            .rounded(LayoutTokens::radius_pill())
            .bg(tokens.surface_pill_track)
            .border_1()
            .border_color(tokens.border_subtle)
            .children(self.items.into_iter().map(|item| {
                let active = item.active;
                let hover_bg = if active {
                    tokens.surface_pill_active
                } else {
                    tokens.surface_item_hover
                };
                div()
                    .id(item.id)
                    .h(px(30.0))
                    .min_w(px(58.0))
                    .px(px(14.0))
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_center()
                    .rounded(LayoutTokens::radius_pill())
                    .border_1()
                    .border_color(if active {
                        tokens.border_card
                    } else {
                        gpui_kit::transparent_black()
                    })
                    .bg(if active {
                        tokens.surface_pill_active
                    } else {
                        gpui_kit::transparent_black()
                    })
                    .text_size(px(13.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(if active {
                        tokens.text_strong
                    } else {
                        tokens.text_secondary
                    })
                    .cursor_pointer()
                    .hover(move |s| s.bg(hover_bg).text_color(tokens.text_strong))
                    .when_some(item.on_click, |el, cb| {
                        el.on_click(move |event, window, cx| cb(event, window, cx))
                    })
                    .child(item.label)
            }))
    }
}

/// 水平子标签栏视觉样式。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[allow(dead_code)]
pub(crate) enum SubTabStyle {
    /// 默认底部分割线样式（保持向后兼容）。
    #[default]
    Underline,
    /// 原型风格胶囊分段轨道（`surface_pill_track` 槽底，激活项实心 `accent` + `accent_fg`）。
    PillTrack,
}

/// 水平分段子标签单项（用于实例详情四标签、添加账号模式切换等二级导航）。
#[allow(dead_code)]
pub(crate) struct SubTabItem {
    id: ElementId,
    label: SharedString,
    icon: Option<IconName>,
    badge: Option<SharedString>,
    active: bool,
    on_click: Option<ClickHandler>,
}

#[allow(dead_code)]
impl SubTabItem {
    /// 构造水平子标签项。
    pub(crate) fn new(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            icon: None,
            badge: None,
            active: false,
            on_click: None,
        }
    }

    /// 附加文字左侧可选的 `14px` 图标。
    pub(crate) fn icon(mut self, icon: IconName) -> Self {
        self.icon = Some(icon);
        self
    }

    /// 附加可选的轻量计数胶囊。
    pub(crate) fn badge(mut self, badge: impl Into<SharedString>) -> Self {
        self.badge = Some(badge.into());
        self
    }

    /// 设置激活状态。
    pub(crate) fn active(mut self, active: bool) -> Self {
        self.active = active;
        self
    }

    /// 绑定点击回调。
    pub(crate) fn on_click(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_click = Some(Rc::new(handler));
        self
    }
}

/// 水平分段子标签栏。
#[derive(IntoElement)]
#[allow(dead_code)]
pub(crate) struct SubTabBar {
    items: Vec<SubTabItem>,
    style: SubTabStyle,
    equal_width: bool,
}

#[allow(dead_code)]
impl SubTabBar {
    /// 构造子标签栏（默认 `SubTabStyle::Underline` 样式）。
    pub(crate) fn new(items: Vec<SubTabItem>) -> Self {
        Self {
            items,
            style: SubTabStyle::Underline,
            equal_width: false,
        }
    }

    /// 设置子标签栏视觉样式。
    pub(crate) fn style(mut self, style: SubTabStyle) -> Self {
        self.style = style;
        self
    }

    /// 快捷切换为胶囊分段轨道样式（`SubTabStyle::PillTrack`）。
    pub(crate) fn pill_track(mut self) -> Self {
        self.style = SubTabStyle::PillTrack;
        self
    }

    /// 设置是否均分宽度（适用于三等分模式切换等场景）。
    pub(crate) fn equal_width(mut self, equal_width: bool) -> Self {
        self.equal_width = equal_width;
        self
    }
}

impl RenderOnce for SubTabBar {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let tokens = SilexTheme::tokens(cx);
        match self.style {
            SubTabStyle::Underline => {
                render_underline_tabs(self.items, self.equal_width, tokens).into_any_element()
            }
            SubTabStyle::PillTrack => {
                render_pill_track_tabs(self.items, self.equal_width, tokens).into_any_element()
            }
        }
    }
}

fn render_underline_tabs(
    items: Vec<SubTabItem>,
    equal_width: bool,
    tokens: ThemeTokens,
) -> impl IntoElement {
    div()
        .when(equal_width, |el| el.w_full())
        .flex()
        .flex_row()
        .items_center()
        .gap(px(6.0))
        .border_b_1()
        .border_color(tokens.border_subtle)
        .pb(px(8.0))
        .children(items.into_iter().map(|item| {
            let active = item.active;
            let text_color = if active {
                tokens.text_strong
            } else {
                tokens.text_secondary
            };
            div()
                .id(item.id)
                .when(equal_width, |el| el.flex_1().justify_center())
                .h(px(32.0))
                .px(px(12.0))
                .flex()
                .flex_row()
                .items_center()
                .gap(px(6.0))
                .rounded(LayoutTokens::radius_sm())
                .border_1()
                .border_color(if active {
                    tokens.accent
                } else {
                    gpui_kit::transparent_black()
                })
                .bg(if active {
                    tokens.accent_soft
                } else {
                    gpui_kit::transparent_black()
                })
                .text_size(px(13.0))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(text_color)
                .cursor_pointer()
                .hover(move |s| {
                    s.bg(if active {
                        tokens.accent_soft
                    } else {
                        tokens.surface_item_hover
                    })
                    .text_color(tokens.text_strong)
                })
                .when_some(item.on_click, |el, cb| {
                    el.on_click(move |event, window, cx| cb(event, window, cx))
                })
                .when_some(item.icon, |el, icon| {
                    el.child(Icon::new(icon).size(px(14.0)).text_color(text_color))
                })
                .child(item.label)
                .when_some(item.badge, |el, badge| {
                    el.child(
                        div()
                            .px(px(7.0))
                            .py(px(1.0))
                            .rounded(LayoutTokens::radius_pill())
                            .bg(tokens.accent_soft)
                            .text_size(px(11.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(tokens.accent)
                            .child(badge),
                    )
                })
        }))
}

fn render_pill_track_tabs(
    items: Vec<SubTabItem>,
    equal_width: bool,
    tokens: ThemeTokens,
) -> impl IntoElement {
    div()
        .when(equal_width, |el| el.w_full())
        .flex()
        .flex_row()
        .items_center()
        .gap(px(4.0))
        .p(px(3.0))
        .rounded(LayoutTokens::radius_sm())
        .bg(tokens.surface_pill_track)
        .border_1()
        .border_color(tokens.border_subtle)
        .children(items.into_iter().map(|item| {
            let active = item.active;
            let text_color = if active {
                tokens.accent_fg
            } else {
                tokens.text_secondary
            };
            div()
                .id(item.id)
                .when(equal_width, |el| el.flex_1().justify_center())
                .h(px(30.0))
                .px(px(12.0))
                .flex()
                .flex_row()
                .items_center()
                .gap(px(6.0))
                .rounded(LayoutTokens::radius_xs())
                .bg(if active {
                    tokens.accent
                } else {
                    gpui_kit::transparent_black()
                })
                .text_size(px(12.5))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(text_color)
                .cursor_pointer()
                .hover(move |s| {
                    s.bg(if active {
                        tokens.accent_hover
                    } else {
                        tokens.surface_item_hover
                    })
                    .text_color(if active {
                        tokens.accent_fg
                    } else {
                        tokens.text_strong
                    })
                })
                .when_some(item.on_click, |el, cb| {
                    el.on_click(move |event, window, cx| cb(event, window, cx))
                })
                .when_some(item.icon, |el, icon| {
                    el.child(Icon::new(icon).size(px(14.0)).text_color(text_color))
                })
                .child(item.label)
                .when_some(item.badge, |el, badge| {
                    el.child(
                        div()
                            .px(px(6.0))
                            .py(px(1.0))
                            .rounded(LayoutTokens::radius_pill())
                            .bg(if active {
                                tokens.accent_fg.opacity(0.20)
                            } else {
                                tokens.accent_soft
                            })
                            .text_size(px(10.5))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(if active {
                                tokens.accent_fg
                            } else {
                                tokens.accent
                            })
                            .child(badge),
                    )
                })
        }))
}

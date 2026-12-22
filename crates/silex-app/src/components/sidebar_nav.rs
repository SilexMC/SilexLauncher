//! 左侧极简窄栏导航积木（`SidebarNav`，固定宽度 `192px`）。
//!
//! 复用于下载中心（`Minecraft` + 社区资源分组）与全局设置页（7 项设置）。

use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::Icon;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, ClickEvent, ElementId, FontWeight, InteractiveElement, IntoElement, ParentElement,
    RenderOnce, SharedString, StatefulInteractiveElement, Styled, Window, div, px,
};

use crate::theme::{LayoutTokens, SilexTheme};

type ClickHandler = Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

/// 左侧窄栏导航单项。
#[allow(dead_code)]
pub(crate) struct SidebarNavItem {
    id: ElementId,
    label: SharedString,
    icon: Option<IconName>,
    active: bool,
    on_click: Option<ClickHandler>,
}

#[allow(dead_code)]
impl SidebarNavItem {
    /// 构造左侧窄栏导航项。
    pub(crate) fn new(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            icon: None,
            active: false,
            on_click: None,
        }
    }

    /// 设置文字左侧可选的 `16px` 图标。
    pub(crate) fn icon(mut self, icon: IconName) -> Self {
        self.icon = Some(icon);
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

/// 左侧窄栏导航分组（可选小标题 + 多条导航项）。
#[allow(dead_code)]
pub(crate) struct SidebarNavGroup {
    heading: Option<SharedString>,
    items: Vec<SidebarNavItem>,
}

#[allow(dead_code)]
impl SidebarNavGroup {
    /// 构造无标题分组。
    pub(crate) fn unlabelled(items: Vec<SidebarNavItem>) -> Self {
        Self {
            heading: None,
            items,
        }
    }

    /// 构造带小标题的分组（例如下载页的「社区资源」分组）。
    pub(crate) fn labelled(heading: impl Into<SharedString>, items: Vec<SidebarNavItem>) -> Self {
        Self {
            heading: Some(heading.into()),
            items,
        }
    }
}

/// 左侧极简窄栏导航容器（宽 `192px`）。
#[derive(IntoElement)]
#[allow(dead_code)]
pub(crate) struct SidebarNav {
    groups: Vec<SidebarNavGroup>,
}

#[allow(dead_code)]
impl SidebarNav {
    /// 构造左侧窄栏容器。
    pub(crate) fn new(groups: Vec<SidebarNavGroup>) -> Self {
        Self { groups }
    }
}

impl RenderOnce for SidebarNav {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let tokens = SilexTheme::tokens(cx);

        div()
            .w(px(LayoutTokens::SIDEBAR_W))
            .flex_shrink_0()
            .h_full()
            .flex()
            .flex_col()
            .gap(px(14.0))
            .px(px(12.0))
            .py(px(16.0))
            .border_r_1()
            .border_color(tokens.border_subtle)
            .bg(tokens.bg_header)
            .children(self.groups.into_iter().map(|group| {
                div()
                    .flex()
                    .flex_col()
                    .gap(px(4.0))
                    .when_some(group.heading, |col, heading| {
                        col.child(
                            div()
                                .px(px(10.0))
                                .pb(px(4.0))
                                .text_size(px(11.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(tokens.text_muted)
                                .child(heading),
                        )
                    })
                    .children(group.items.into_iter().map(|item| {
                        let active = item.active;
                        let icon_color = if active {
                            tokens.accent
                        } else {
                            tokens.text_secondary
                        };
                        div()
                            .id(item.id)
                            .h(px(34.0))
                            .px(px(10.0))
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(8.0))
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
                            .font_weight(if active {
                                FontWeight::SEMIBOLD
                            } else {
                                FontWeight::MEDIUM
                            })
                            .text_color(icon_color)
                            .cursor_pointer()
                            .hover(move |s| {
                                s.bg(if active {
                                    tokens.accent_soft
                                } else {
                                    tokens.surface_item_hover
                                })
                                .text_color(if active {
                                    tokens.accent
                                } else {
                                    tokens.text_strong
                                })
                            })
                            .when_some(item.on_click, |el, cb| {
                                el.on_click(move |event, window, cx| cb(event, window, cx))
                            })
                            .when_some(item.icon, |el, icon| {
                                el.child(Icon::new(icon).size(px(16.0)).text_color(icon_color))
                            })
                            .child(item.label)
                    }))
            }))
    }
}

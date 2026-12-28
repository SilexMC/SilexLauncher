//! 水平分段子标签栏类型定义与构建器（`SubTabBar`、`SubTabItem`、`SubTabStyle`）。

use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::{App, ClickEvent, ElementId, IntoElement, RenderOnce, SharedString, Window};

use super::ClickHandler;
use super::sub_tab_render::{render_pill_track_tabs, render_underline_tabs};
use crate::ui::theme::SilexTheme;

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
    pub(super) id: ElementId,
    pub(super) label: SharedString,
    pub(super) icon: Option<IconName>,
    pub(super) badge: Option<SharedString>,
    pub(super) active: bool,
    pub(super) on_click: Option<ClickHandler>,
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
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let tokens = SilexTheme::tokens(cx);
        let group_key = self
            .items
            .first()
            .map(|item| format!("subtab-{:?}", item.id))
            .unwrap_or_else(|| "subtab-empty".to_owned());
        match self.style {
            SubTabStyle::Underline => {
                render_underline_tabs(self.items, self.equal_width, &group_key, tokens, window, cx)
                    .into_any_element()
            }
            SubTabStyle::PillTrack => {
                render_pill_track_tabs(self.items, self.equal_width, &group_key, tokens, window, cx)
                    .into_any_element()
            }
        }
    }
}

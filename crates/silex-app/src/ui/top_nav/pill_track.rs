//! 顶栏视觉居中分段胶囊导航轨道（`TopNavTrack`）与单项（`PillNavItem`）。

use std::cell::RefCell;
use std::rc::Rc;

use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, ClickEvent, ElementId, FontWeight, InteractiveElement, IntoElement, ParentElement,
    RenderOnce, SharedString, StatefulInteractiveElement, Styled, Window, div, px,
};

use super::ClickHandler;
use super::spring_layout::{
    HorizontalNavLayout, HorizontalSpringConfig, compute_horizontal_spring, render_tab_rect_probe,
    render_track_origin_probe,
};
use crate::ui::theme::{LayoutTokens, SilexTheme, ThemeTokens};

/// 顶栏分段胶囊导航单项（纯净二字标签，严禁在此叠加角标）。
pub(crate) struct PillNavItem {
    id: ElementId,
    label: SharedString,
    active: bool,
    on_click: Option<ClickHandler>,
}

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
pub(crate) struct TopNavTrack {
    items: Vec<PillNavItem>,
}

impl TopNavTrack {
    /// 构造顶栏胶囊轨道。
    pub(crate) fn new(items: Vec<PillNavItem>) -> Self {
        Self { items }
    }
}

impl RenderOnce for TopNavTrack {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let tokens = SilexTheme::tokens(cx);
        let active_idx = self.items.iter().position(|item| item.active);
        let config = HorizontalSpringConfig {
            layout_key: "top-nav-spring-layout".into(),
            left_id: "top-nav-pill-left".into(),
            right_id: "top-nav-pill-right".into(),
            leading_ms: 240,
            leading_damping: 0.70,
            trailing_ms: 380,
            trailing_damping: 0.78,
            min_width_px: 24.0,
        };
        let (layout_rc, indicator_bounds) =
            compute_horizontal_spring(config, self.items.len(), active_idx, window, cx);
        let has_indicator = indicator_bounds.is_some();

        div()
            .flex()
            .flex_row()
            .flex_shrink_0()
            .items_center()
            .p(px(4.0))
            .rounded(LayoutTokens::radius_pill())
            .bg(tokens.surface_pill_track)
            .border_1()
            .border_color(tokens.border_subtle)
            .child(
                div()
                    .relative()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(4.0))
                    .child(render_track_origin_probe(Rc::clone(&layout_rc)))
                    // 弹簧滑动液态胶囊指示器
                    .when_some(indicator_bounds, |el, (pill_left, pill_width)| {
                        el.child(
                            div()
                                .id("top-nav-sliding-pill")
                                .absolute()
                                .top_0()
                                .bottom_0()
                                .left(pill_left)
                                .w(pill_width)
                                .rounded(LayoutTokens::radius_pill())
                                .bg(tokens.surface_pill_active)
                                .border_1()
                                .border_color(tokens.border_card)
                                .shadow(tokens.shadow_card()),
                        )
                    })
                    .children(self.items.into_iter().enumerate().map(|(idx, item)| {
                        render_pill_nav_item(
                            item,
                            idx,
                            has_indicator,
                            Rc::clone(&layout_rc),
                            tokens,
                        )
                    })),
            )
    }
}

fn render_pill_nav_item(
    item: PillNavItem,
    idx: usize,
    has_indicator: bool,
    layout_rc: Rc<RefCell<HorizontalNavLayout>>,
    tokens: ThemeTokens,
) -> impl IntoElement {
    let active = item.active;
    let hover_bg = if active {
        gpui_kit::transparent_black()
    } else {
        tokens.surface_item_hover
    };

    div()
        .id(item.id)
        .relative()
        .h(px(30.0))
        .min_w(px(58.0))
        .px(px(14.0))
        .flex()
        .flex_row()
        .items_center()
        .justify_center()
        .rounded(LayoutTokens::radius_pill())
        .when(!has_indicator && active, |el| {
            el.border_1()
                .border_color(tokens.border_card)
                .bg(tokens.surface_pill_active)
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
        .child(render_tab_rect_probe(layout_rc, idx))
        .child(item.label)
}

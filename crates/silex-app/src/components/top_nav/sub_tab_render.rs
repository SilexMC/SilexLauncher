//! 水平分段子标签栏的下划线与胶囊轨道两种渲染实现。

use std::cell::RefCell;
use std::rc::Rc;

use gpui_kit::component::Icon;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, FontWeight, InteractiveElement, IntoElement, ParentElement, StatefulInteractiveElement,
    Styled, Window, div, px,
};

use super::spring_layout::{
    HorizontalNavLayout, HorizontalSpringConfig, compute_horizontal_spring, render_tab_rect_probe,
    render_track_origin_probe,
};
use super::sub_tab_bar::SubTabItem;
use crate::theme::{LayoutTokens, ThemeTokens};

fn sub_tab_spring_config(group_key: &str, min_width_px: f32) -> HorizontalSpringConfig {
    HorizontalSpringConfig {
        layout_key: format!("{group_key}-layout").into(),
        left_id: format!("{group_key}-left").into(),
        right_id: format!("{group_key}-right").into(),
        leading_ms: 230,
        leading_damping: 0.72,
        trailing_ms: 360,
        trailing_damping: 0.80,
        min_width_px,
    }
}

pub(super) fn render_underline_tabs(
    items: Vec<SubTabItem>,
    equal_width: bool,
    group_key: &str,
    tokens: ThemeTokens,
    window: &mut Window,
    cx: &mut App,
) -> impl IntoElement {
    let active_idx = items.iter().position(|item| item.active);
    let config = sub_tab_spring_config(group_key, 20.0);
    let (layout_rc, indicator_bounds) =
        compute_horizontal_spring(config, items.len(), active_idx, window, cx);
    let has_indicator = indicator_bounds.is_some();

    div()
        .relative()
        .when(equal_width, |el| el.w_full())
        .flex()
        .flex_row()
        .items_center()
        .gap(px(6.0))
        .border_b_1()
        .border_color(tokens.border_subtle)
        .pb(px(8.0))
        .child(render_track_origin_probe(layout_rc.clone()))
        .when_some(indicator_bounds, |el, (left, width)| {
            el.child(
                div()
                    .absolute()
                    .bottom(px(-1.0))
                    .left(left)
                    .w(width)
                    .h(px(2.0))
                    .rounded(LayoutTokens::radius_pill())
                    .bg(tokens.accent),
            )
        })
        .children(items.into_iter().enumerate().map(|(idx, item)| {
            render_underline_tab_item(
                item,
                idx,
                equal_width,
                has_indicator,
                layout_rc.clone(),
                tokens,
            )
        }))
}

fn render_underline_tab_item(
    item: SubTabItem,
    idx: usize,
    equal_width: bool,
    has_indicator: bool,
    layout_rc: Rc<RefCell<HorizontalNavLayout>>,
    tokens: ThemeTokens,
) -> impl IntoElement {
    let active = item.active;
    let text_color = if active {
        tokens.text_strong
    } else {
        tokens.text_secondary
    };

    div()
        .id(item.id)
        .relative()
        .when(equal_width, |el| el.flex_1().justify_center())
        .h(px(32.0))
        .px(px(12.0))
        .flex()
        .flex_row()
        .items_center()
        .gap(px(6.0))
        .rounded(LayoutTokens::radius_sm())
        .when(!has_indicator && active, |el| {
            el.border_1().border_color(tokens.accent)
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
        .child(render_tab_rect_probe(layout_rc, idx))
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
}

pub(super) fn render_pill_track_tabs(
    items: Vec<SubTabItem>,
    equal_width: bool,
    group_key: &str,
    tokens: ThemeTokens,
    window: &mut Window,
    cx: &mut App,
) -> impl IntoElement {
    let active_idx = items.iter().position(|item| item.active);
    let config = sub_tab_spring_config(group_key, 24.0);
    let (layout_rc, indicator_bounds) =
        compute_horizontal_spring(config, items.len(), active_idx, window, cx);
    let has_indicator = indicator_bounds.is_some();

    div()
        .when(equal_width, |el| el.w_full())
        .p(px(3.0))
        .rounded(LayoutTokens::radius_sm())
        .bg(tokens.surface_pill_track)
        .border_1()
        .border_color(tokens.border_subtle)
        .child(
            div()
                .relative()
                .when(equal_width, |el| el.w_full())
                .flex()
                .flex_row()
                .items_center()
                .gap(px(4.0))
                .child(render_track_origin_probe(layout_rc.clone()))
                .when_some(indicator_bounds, |el, (left, width)| {
                    el.child(
                        div()
                            .absolute()
                            .top_0()
                            .bottom_0()
                            .left(left)
                            .w(width)
                            .rounded(LayoutTokens::radius_xs())
                            .bg(tokens.accent),
                    )
                })
                .children(items.into_iter().enumerate().map(|(idx, item)| {
                    render_pill_track_tab_item(
                        item,
                        idx,
                        equal_width,
                        has_indicator,
                        layout_rc.clone(),
                        tokens,
                    )
                })),
        )
}

fn render_pill_track_tab_item(
    item: SubTabItem,
    idx: usize,
    equal_width: bool,
    has_indicator: bool,
    layout_rc: Rc<RefCell<HorizontalNavLayout>>,
    tokens: ThemeTokens,
) -> impl IntoElement {
    let active = item.active;
    let text_color = if active {
        tokens.accent_fg
    } else {
        tokens.text_secondary
    };

    div()
        .id(item.id)
        .relative()
        .when(equal_width, |el| el.flex_1().justify_center())
        .h(px(30.0))
        .px(px(12.0))
        .flex()
        .flex_row()
        .items_center()
        .gap(px(6.0))
        .rounded(LayoutTokens::radius_xs())
        .when(!has_indicator && active, |el| el.bg(tokens.accent))
        .text_size(px(12.5))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(text_color)
        .cursor_pointer()
        .hover(move |s| {
            s.bg(if active {
                gpui_kit::transparent_black()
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
        .child(render_tab_rect_probe(layout_rc, idx))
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
}

//! Modrinth 筛选栏弹出菜单共享列表外壳与选项行组件。

use gpui_kit::assets::IconName;
use gpui_kit::component::Icon;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Div, FontWeight, InteractiveElement, IntoElement, ParentElement, StatefulInteractiveElement,
    Styled, div, px,
};
use rust_i18n::t;

use crate::theme::ThemeTokens;

/// 渲染筛选弹出菜单的统一外壳（"全部"选项 + 分割线 + 可滚动选项区）。
pub(super) fn render_popover_shell<F>(
    width: f32,
    scroll_id: &'static str,
    all_selected: bool,
    all_row_id: (&'static str, usize),
    on_clear: F,
    rows: Vec<impl IntoElement>,
    tokens: ThemeTokens,
) -> Div
where
    F: Fn(&gpui_kit::ClickEvent, &mut gpui_kit::Window, &mut gpui_kit::App) + 'static,
{
    div()
        .w(px(width))
        .flex()
        .flex_col()
        .gap(px(2.0))
        .child(render_option_row(
            all_row_id,
            t!("downloads.community_all").to_string(),
            all_selected,
            false,
            tokens,
            on_clear,
        ))
        .child(
            div()
                .h(px(1.0))
                .w_full()
                .my(px(2.0))
                .bg(tokens.border_subtle),
        )
        .child(
            div()
                .id(scroll_id)
                .max_h(px(240.0))
                .w_full()
                .flex()
                .flex_col()
                .gap(px(1.0))
                .children(rows)
                .overflow_y_scrollbar(),
        )
}

/// 渲染单选或多选弹出列表中的单个选项行。
pub(super) fn render_option_row<F>(
    id: (&'static str, usize),
    label: String,
    active: bool,
    with_checkbox: bool,
    tokens: ThemeTokens,
    on_click: F,
) -> impl IntoElement
where
    F: Fn(&gpui_kit::ClickEvent, &mut gpui_kit::Window, &mut gpui_kit::App) + 'static,
{
    let base = div()
        .id(id)
        .w_full()
        .px(px(10.0))
        .py(px(6.0))
        .rounded(px(6.0))
        .cursor_pointer()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(8.0))
        .text_size(px(12.5))
        .font_weight(if active {
            FontWeight::SEMIBOLD
        } else {
            FontWeight::NORMAL
        })
        .text_color(if active {
            tokens.accent
        } else {
            tokens.text_primary
        })
        .when(active, |row| row.bg(tokens.accent.opacity(0.14)))
        .hover(move |s| s.bg(tokens.surface_item_hover))
        .on_click(on_click);

    if with_checkbox {
        base.child(
            div()
                .size(px(14.0))
                .rounded(px(4.0))
                .border_1()
                .border_color(if active {
                    tokens.accent
                } else {
                    tokens.border_strong
                })
                .when(active, |box_el| box_el.bg(tokens.accent))
                .flex()
                .items_center()
                .justify_center()
                .when(active, |box_el| {
                    box_el.child(
                        Icon::new(IconName::Check)
                            .size(px(10.0))
                            .text_color(tokens.bg_window),
                    )
                }),
        )
        .child(div().flex_1().min_w_0().truncate().child(label))
    } else {
        base.justify_between()
            .child(div().truncate().child(label))
            .when(active, |row| {
                row.child(
                    Icon::new(IconName::Check)
                        .size(px(13.0))
                        .text_color(tokens.accent),
                )
            })
    }
}

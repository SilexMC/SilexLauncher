//! Modrinth 筛选栏分类多选抽屉外壳、「全部」清除行与弹簧勾选行组件。

use std::time::Duration;

use gpui_kit::assets::IconName;
use gpui_kit::base::{Spring, spring};
use gpui_kit::component::Icon;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, Div, FontWeight, InteractiveElement, IntoElement, ParentElement, SharedString,
    StatefulInteractiveElement, Styled, Window, div, px,
};
use rust_i18n::t;

use crate::ui::theme::ThemeTokens;
use crate::ui::widgets::motion::{
    CascadeMotion, EntranceMotion, cascade_row_entrance_with_id, keyed_entrance,
};

/// 分类多选弹出抽屉外壳的渲染配置参数。
pub(super) struct CategoryPopoverProps<F, E> {
    pub(super) open_epoch: u64,
    pub(super) width: f32,
    pub(super) all_selected: bool,
    pub(super) on_clear: F,
    pub(super) rows: Vec<E>,
    pub(super) tokens: ThemeTokens,
}

/// 渲染「分类」多选抽屉：弹性展开 + 勾选框填充与对勾弹跳（overshoot spring）。
pub(super) fn render_category_popover_shell<F, E>(
    props: CategoryPopoverProps<F, E>,
    window: &mut Window,
    cx: &mut App,
) -> Div
where
    F: Fn(&gpui_kit::ClickEvent, &mut Window, &mut App) + 'static,
    E: IntoElement,
{
    let CategoryPopoverProps {
        open_epoch,
        width,
        all_selected,
        on_clear,
        rows,
        tokens,
    } = props;
    let anim_id = "mr-cat-popover-anim";
    let (drawer_opacity, drawer_offset_y) = keyed_entrance(
        anim_id,
        open_epoch,
        EntranceMotion::new(-8.0, 210),
        window,
        cx,
    );
    let animated_rows: Vec<_> = rows
        .into_iter()
        .enumerate()
        .map(|(idx, row)| {
            let row_id: SharedString = format!("{anim_id}-row-{idx}").into();
            let (row_opacity, row_offset_y) = cascade_row_entrance_with_id(
                row_id,
                open_epoch,
                idx,
                CascadeMotion::new(16, 6.0),
                window,
                cx,
            );
            div().opacity(row_opacity).mt(row_offset_y).child(row)
        })
        .collect();

    div()
        .w(px(width))
        .max_h(px(296.0 * drawer_opacity))
        .overflow_hidden()
        .opacity(drawer_opacity)
        .mt(drawer_offset_y)
        .flex()
        .flex_col()
        .gap(px(2.0))
        .child(render_all_row(
            SharedString::from("mr-cat-opt-all"),
            all_selected,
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
                .id("mr-cat-multi-scroll")
                .max_h(px(240.0))
                .w_full()
                .flex()
                .flex_col()
                .gap(px(1.0))
                .children(animated_rows)
                .overflow_y_scrollbar(),
        )
}

/// 渲染顶置「全部」清除选项行。
pub(super) fn render_all_row<F>(
    id: SharedString,
    active: bool,
    tokens: ThemeTokens,
    on_click: F,
) -> impl IntoElement + use<F>
where
    F: Fn(&gpui_kit::ClickEvent, &mut Window, &mut App) + 'static,
{
    div()
        .id(id)
        .w_full()
        .px(px(10.0))
        .py(px(6.0))
        .rounded(px(6.0))
        .cursor_pointer()
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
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
        .on_click(on_click)
        .child(
            div()
                .truncate()
                .child(t!("downloads.community_all").to_string()),
        )
        .when(active, |row| {
            row.child(
                Icon::new(IconName::Check)
                    .size(px(13.0))
                    .text_color(tokens.accent),
            )
        })
}

/// 分类多选选项行的渲染配置参数。
pub(super) struct CheckboxOptionRowProps<F> {
    pub(super) id: (&'static str, usize),
    pub(super) label: String,
    pub(super) active: bool,
    pub(super) tokens: ThemeTokens,
    pub(super) on_click: F,
}

/// 渲染分类多选弹出列表中的单个选项行（带弹簧勾选填充与对勾弹跳效果）。
pub(super) fn render_checkbox_option_row<F>(
    props: CheckboxOptionRowProps<F>,
    window: &mut Window,
    cx: &mut App,
) -> impl IntoElement + use<F>
where
    F: Fn(&gpui_kit::ClickEvent, &mut Window, &mut App) + 'static,
{
    let CheckboxOptionRowProps {
        id,
        label,
        active,
        tokens,
        on_click,
    } = props;
    let spring_id: SharedString = format!("mr-cat-check-pop-{}", id.1).into();
    let pop = spring(
        spring_id,
        if active { 1.0_f32 } else { 0.0_f32 },
        Spring::new(Duration::from_millis(185)).with_damping(0.66),
        window,
        cx,
    )
    .clamp(0.0, 1.18);
    let fill_t = pop.clamp(0.0, 1.0);
    let icon_size = (10.5_f32 * pop).max(0.0);

    div()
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
        .bg(tokens.accent.opacity(0.14 * fill_t))
        .hover(move |s| s.bg(tokens.surface_item_hover))
        .on_click(on_click)
        .child(
            div()
                .relative()
                .size(px(14.0))
                .rounded(px(4.0))
                .border_1()
                .border_color(if fill_t > 0.35 {
                    tokens.accent
                } else {
                    tokens.border_strong
                })
                .bg(tokens.accent.opacity(fill_t))
                .flex()
                .items_center()
                .justify_center()
                .when(icon_size > 0.5, |box_el| {
                    box_el.child(
                        Icon::new(IconName::Check)
                            .size(px(icon_size))
                            .opacity(fill_t)
                            .text_color(tokens.accent_fg),
                    )
                }),
        )
        .child(div().flex_1().min_w_0().truncate().child(label))
}

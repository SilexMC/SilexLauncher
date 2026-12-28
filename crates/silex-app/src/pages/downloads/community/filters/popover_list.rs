//! Modrinth 筛选栏弹出菜单共享列表外壳、版本弹簧滑块与分类弹性勾选组件。

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use gpui_kit::assets::IconName;
use gpui_kit::base::{Spring, spring};
use gpui_kit::component::Icon;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, Div, Entity, FontWeight, InteractiveElement, IntoElement, ParentElement, Pixels,
    SharedString, StatefulInteractiveElement, Styled, Window, canvas, div, px,
};
use rust_i18n::t;

use crate::ui::theme::ThemeTokens;
use crate::ui::widgets::motion::{cascade_row_entrance_with_id, keyed_entrance};

/// 单选下拉列表行相对坐标与弹簧悬停高亮快照状态。
#[derive(Default)]
struct HoverPillLayout {
    origin_y: Option<Pixels>,
    row_rects: Vec<Option<(Pixels, Pixels)>>,
    last_target: Option<(Pixels, Pixels)>,
    was_hidden: bool,
    snap_epoch: u64,
}

/// 根据当前悬停行索引计算共享弹簧高亮滑块的位置、高度与透明度。
fn compute_hover_spring(
    id_prefix: &'static str,
    total_rows: usize,
    hovered_idx: Option<usize>,
    layout_rc: &Rc<RefCell<HoverPillLayout>>,
    window: &mut Window,
    cx: &mut App,
) -> Option<(Pixels, Pixels, f32)> {
    let opacity_id: SharedString = format!("{id_prefix}-hover-opacity").into();
    let opacity_target = if hovered_idx.is_some() { 1.0_f32 } else { 0.0 };
    let opacity = spring(
        opacity_id,
        opacity_target,
        Spring::new(Duration::from_millis(85)).with_damping(0.95),
        window,
        cx,
    )
    .clamp(0.0, 1.0);

    let (target_rect, snap_epoch) = {
        let mut layout = layout_rc.borrow_mut();
        if layout.row_rects.len() != total_rows {
            layout.row_rects.resize(total_rows, None);
        }
        let current = hovered_idx.and_then(|idx| layout.row_rects.get(idx).copied().flatten());
        if let Some(rect) = current {
            if layout.was_hidden {
                layout.snap_epoch = layout.snap_epoch.wrapping_add(1);
                layout.was_hidden = false;
            }
            layout.last_target = Some(rect);
        } else if hovered_idx.is_none() && opacity < 0.04 {
            layout.was_hidden = true;
        }
        (layout.last_target, layout.snap_epoch)
    };

    let (to_top, to_height) = target_rect?;
    if opacity < 0.01 && hovered_idx.is_none() {
        return None;
    }

    let slide_spring = Spring::new(Duration::from_millis(100)).with_damping(0.9);
    let top_id: SharedString = format!("{id_prefix}-hover-top-{snap_epoch}").into();
    let height_id: SharedString = format!("{id_prefix}-hover-height-{snap_epoch}").into();
    let top = spring(top_id, to_top, slide_spring, window, cx);
    let height = spring(height_id, to_height, slide_spring, window, cx).max(px(0.0));
    Some((top, height, opacity))
}

pub(super) type ClearRowHandler =
    Box<dyn Fn(&gpui_kit::ClickEvent, &mut Window, &mut App) + 'static>;

/// 渲染单选抽屉：弹性展开 + 共享弹簧悬停滑块（游戏版本、加载器、排序共用）。
#[allow(clippy::too_many_arguments)]
pub(super) fn render_spring_single_select_shell<G>(
    id_prefix: &'static str,
    open_epoch: u64,
    width: f32,
    all_row: Option<(bool, ClearRowHandler)>,
    items: Vec<(String, bool, G)>,
    tokens: ThemeTokens,
    window: &mut Window,
    cx: &mut App,
) -> Div
where
    G: Fn(&gpui_kit::ClickEvent, &mut Window, &mut App) + 'static,
{
    let anim_id: SharedString = format!("{id_prefix}-popover-anim").into();
    let (drawer_opacity, drawer_offset_y) =
        keyed_entrance(anim_id.clone(), open_epoch, 0, -8.0, 210, window, cx);

    let hovered_key: SharedString = format!("{id_prefix}-hovered-idx").into();
    let layout_key: SharedString = format!("{id_prefix}-hover-layout").into();
    let hovered_state: Entity<Option<usize>> = window.use_keyed_state(hovered_key, cx, |_, _| None);
    let layout_state: Entity<Rc<RefCell<HoverPillLayout>>> =
        window.use_keyed_state(layout_key, cx, |_, _| {
            Rc::new(RefCell::new(HoverPillLayout::default()))
        });
    let layout_rc = layout_state.read(cx).clone();
    let total_rows = items.len();
    let hovered_idx = *hovered_state.read(cx);
    let hover_pill =
        compute_hover_spring(id_prefix, total_rows, hovered_idx, &layout_rc, window, cx);

    let list_inner_id: SharedString = format!("{id_prefix}-hover-list-inner").into();
    let origin_layout = layout_rc.clone();
    let list_leave_state = hovered_state.clone();
    let mut list_inner = div()
        .id(list_inner_id)
        .relative()
        .w_full()
        .flex()
        .flex_col()
        .gap(px(1.0))
        .on_hover(move |&is_hovered, window, cx| {
            if !is_hovered {
                let mut changed = false;
                list_leave_state.update(cx, |cur, _cx| {
                    if cur.is_some() {
                        *cur = None;
                        changed = true;
                    }
                });
                if changed {
                    window.refresh();
                }
            }
        })
        .child(
            div().absolute().inset_0().child(
                canvas(
                    move |bounds, _window, _cx| {
                        origin_layout.borrow_mut().origin_y = Some(bounds.origin.y);
                    },
                    |_, _, _, _| {},
                )
                .size_full(),
            ),
        );

    if let Some((top, height, opacity)) = hover_pill {
        list_inner = list_inner.child(
            div()
                .absolute()
                .left_0()
                .right_0()
                .top(top)
                .h(height)
                .opacity(opacity)
                .rounded(px(6.0))
                .bg(tokens.surface_item_hover)
                .border_1()
                .border_color(tokens.accent.opacity(0.28)),
        );
    }

    for (idx, (label, active, on_click)) in items.into_iter().enumerate() {
        let row_anim_id: SharedString = format!("{anim_id}-row-{idx}").into();
        let (row_opacity, row_offset_y) =
            cascade_row_entrance_with_id(row_anim_id, open_epoch, idx, 14, 5.0, window, cx);
        let row_layout = layout_rc.clone();
        let row_hover_state = hovered_state.clone();
        let row_id: SharedString = format!("{id_prefix}-opt-{idx}").into();

        let row = div()
            .id(row_id)
            .relative()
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
            .when(active, |r| r.bg(tokens.accent.opacity(0.14)))
            .on_hover(move |&is_hovered, window, cx| {
                if is_hovered {
                    let mut changed = false;
                    row_hover_state.update(cx, |cur, _cx| {
                        if *cur != Some(idx) {
                            *cur = Some(idx);
                            changed = true;
                        }
                    });
                    if changed {
                        window.refresh();
                    }
                }
            })
            .on_click(on_click)
            .child(
                div().absolute().inset_0().child(
                    canvas(
                        move |bounds, window, _cx| {
                            let mut layout = row_layout.borrow_mut();
                            let Some(oy) = layout.origin_y else {
                                return;
                            };
                            if idx >= layout.row_rects.len() {
                                layout.row_rects.resize(idx + 1, None);
                            }
                            let next = (bounds.origin.y - oy, bounds.size.height);
                            let changed = layout.row_rects[idx].is_none_or(|(py_y, py_h)| {
                                (py_y - next.0).abs() > px(0.5) || (py_h - next.1).abs() > px(0.5)
                            });
                            if changed {
                                layout.row_rects[idx] = Some(next);
                                window.request_animation_frame();
                            }
                        },
                        |_, _, _, _| {},
                    )
                    .size_full(),
                ),
            )
            .child(div().truncate().child(label))
            .when(active, |r| {
                r.child(
                    Icon::new(IconName::Check)
                        .size(px(13.0))
                        .text_color(tokens.accent),
                )
            });

        list_inner = list_inner.child(div().opacity(row_opacity).mt(row_offset_y).child(row));
    }

    let scroll_id: SharedString = format!("{id_prefix}-scroll").into();
    let mut shell = div()
        .w(px(width))
        .max_h(px(296.0 * drawer_opacity))
        .overflow_hidden()
        .opacity(drawer_opacity)
        .mt(drawer_offset_y)
        .flex()
        .flex_col()
        .gap(px(2.0));

    if let Some((all_selected, on_clear)) = all_row {
        let all_id: SharedString = format!("{id_prefix}-opt-all").into();
        shell = shell
            .child(render_all_row(
                all_id,
                all_selected,
                tokens,
                move |e, w, c| {
                    on_clear(e, w, c);
                },
            ))
            .child(
                div()
                    .h(px(1.0))
                    .w_full()
                    .my(px(2.0))
                    .bg(tokens.border_subtle),
            );
    }

    shell.child(
        div()
            .id(scroll_id)
            .max_h(px(240.0))
            .w_full()
            .flex()
            .flex_col()
            .child(list_inner)
            .overflow_y_scrollbar(),
    )
}

/// 渲染「分类」多选抽屉：弹性展开 + 勾选框填充与对勾弹跳（overshoot spring）。
#[allow(clippy::too_many_arguments)]
pub(super) fn render_category_popover_shell<F>(
    open_epoch: u64,
    width: f32,
    all_selected: bool,
    on_clear: F,
    rows: Vec<impl IntoElement>,
    tokens: ThemeTokens,
    window: &mut Window,
    cx: &mut App,
) -> Div
where
    F: Fn(&gpui_kit::ClickEvent, &mut Window, &mut App) + 'static,
{
    let anim_id = "mr-cat-popover-anim";
    let (drawer_opacity, drawer_offset_y) =
        keyed_entrance(anim_id, open_epoch, 0, -8.0, 210, window, cx);
    let animated_rows: Vec<_> = rows
        .into_iter()
        .enumerate()
        .map(|(idx, row)| {
            let row_id: SharedString = format!("{anim_id}-row-{idx}").into();
            let (row_opacity, row_offset_y) =
                cascade_row_entrance_with_id(row_id, open_epoch, idx, 16, 6.0, window, cx);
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
fn render_all_row<F>(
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

/// 渲染分类多选弹出列表中的单个选项行（带弹簧勾选填充与对勾弹跳效果）。
#[allow(clippy::too_many_arguments)]
pub(super) fn render_checkbox_option_row<F>(
    id: (&'static str, usize),
    label: String,
    active: bool,
    tokens: ThemeTokens,
    window: &mut Window,
    cx: &mut App,
    on_click: F,
) -> impl IntoElement + use<F>
where
    F: Fn(&gpui_kit::ClickEvent, &mut Window, &mut App) + 'static,
{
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

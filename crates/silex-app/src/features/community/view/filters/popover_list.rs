//! Modrinth 筛选栏弹出菜单共享单选抽屉外壳与弹簧悬停滑块。

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use gpui_kit::assets::IconName;
use gpui_kit::base::{Spring, spring};
use gpui_kit::component::Icon;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, Div, Entity, FontWeight, InteractiveElement, ParentElement, Pixels, SharedString,
    StatefulInteractiveElement, Styled, Window, canvas, div, px,
};

use crate::features::community::view::filters::popover_list_rows::render_all_row;
use crate::ui::theme::ThemeTokens;
use crate::ui::widgets::motion::{
    CascadeMotion, EntranceMotion, cascade_row_entrance_with_id, keyed_entrance,
};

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

/// 单选弹出抽屉外壳的渲染配置参数。
pub(super) struct SingleSelectPopoverProps<G> {
    pub(super) id_prefix: &'static str,
    pub(super) open_epoch: u64,
    pub(super) width: f32,
    pub(super) all_row: Option<(bool, ClearRowHandler)>,
    pub(super) items: Vec<(SharedString, bool, G)>,
    pub(super) tokens: ThemeTokens,
}

/// 渲染单选抽屉：弹性展开 + 共享弹簧悬停滑块（游戏版本、加载器、排序共用）。
pub(super) fn render_spring_single_select_shell<G>(
    props: SingleSelectPopoverProps<G>,
    window: &mut Window,
    cx: &mut App,
) -> Div
where
    G: Fn(&gpui_kit::ClickEvent, &mut Window, &mut App) + 'static,
{
    let SingleSelectPopoverProps {
        id_prefix,
        open_epoch,
        width,
        all_row,
        items,
        tokens,
    } = props;
    let anim_id: SharedString = format!("{id_prefix}-popover-anim").into();
    let (drawer_opacity, drawer_offset_y) = keyed_entrance(
        anim_id.clone(),
        open_epoch,
        EntranceMotion::new(-8.0, 210),
        window,
        cx,
    );

    let hovered_key: SharedString = format!("{id_prefix}-hovered-idx").into();
    let layout_key: SharedString = format!("{id_prefix}-hover-layout").into();
    let hovered_state: Entity<Option<usize>> = window.use_keyed_state(hovered_key, cx, |_, _| None);
    let layout_state: Entity<Rc<RefCell<HoverPillLayout>>> =
        window.use_keyed_state(layout_key, cx, |_, _| {
            Rc::new(RefCell::new(HoverPillLayout::default()))
        });
    let layout_rc = Rc::clone(layout_state.read(cx));
    let total_rows = items.len();
    let hovered_idx = *hovered_state.read(cx);
    let hover_pill =
        compute_hover_spring(id_prefix, total_rows, hovered_idx, &layout_rc, window, cx);

    let list_inner_id: SharedString = format!("{id_prefix}-hover-list-inner").into();
    let origin_layout = Rc::clone(&layout_rc);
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
        let (row_opacity, row_offset_y) = cascade_row_entrance_with_id(
            row_anim_id,
            open_epoch,
            idx,
            CascadeMotion::new(14, 5.0),
            window,
            cx,
        );
        let row_layout = Rc::clone(&layout_rc);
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

//! 搜索结果列表弹簧滑动悬停高亮布局探针与背景计算。

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use gpui_kit::base::{Spring, spring};
use gpui_kit::{
    App, IntoElement, ParentElement, Pixels, SharedString, Styled, Window, canvas, div, px,
};

use crate::theme::{LayoutTokens, ThemeTokens};

/// 列表行相对坐标与弹簧悬停高亮快照状态。
#[derive(Default)]
pub(super) struct HitListLayout {
    pub(super) origin_y: Option<Pixels>,
    /// 每行相对于列表顶部的 `(rel_top, height)`（滚动不变，避免滚动时帧间差值瞬移）。
    pub(super) row_rects: Vec<Option<(Pixels, Pixels)>>,
    pub(super) last_target: Option<(Pixels, Pixels)>,
    pub(super) was_hidden: bool,
    pub(super) snap_epoch: u64,
}

/// 根据当前悬停行索引计算滑动背景板的弹簧位置、高度与透明度。
pub(super) fn compute_hover_spring(
    total_rows: usize,
    hovered_idx: Option<usize>,
    layout_rc: &Rc<RefCell<HitListLayout>>,
    window: &mut Window,
    cx: &mut App,
) -> Option<(Pixels, Pixels, f32)> {
    let opacity_target = if hovered_idx.is_some() { 1.0_f32 } else { 0.0 };
    let opacity = spring(
        "mr-hit-hover-opacity",
        opacity_target,
        Spring::new(Duration::from_millis(90)).with_damping(0.95),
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

    let slide_spring = Spring::new(Duration::from_millis(105)).with_damping(0.92);
    let top_id: SharedString = format!("mr-hit-hover-top-{snap_epoch}").into();
    let height_id: SharedString = format!("mr-hit-hover-height-{snap_epoch}").into();
    let top = spring(top_id, to_top, slide_spring, window, cx);
    let height = spring(height_id, to_height, slide_spring, window, cx).max(px(0.0));
    Some((top, height, opacity))
}

/// 渲染列表顶部原点坐标探针层。
pub(super) fn render_list_origin_probe(layout_rc: Rc<RefCell<HitListLayout>>) -> impl IntoElement {
    div().absolute().inset_0().child(
        canvas(
            move |bounds, _window, _cx| {
                layout_rc.borrow_mut().origin_y = Some(bounds.origin.y);
            },
            |_, _, _, _| {},
        )
        .size_full(),
    )
}

/// 渲染绝对定位的弹簧滑动悬停背景高亮层。
pub(super) fn render_hover_backdrop(
    top: Pixels,
    height: Pixels,
    opacity: f32,
    tokens: ThemeTokens,
) -> impl IntoElement {
    div()
        .absolute()
        .left_0()
        .right_0()
        .top(top + px(1.0))
        .h((height - px(2.0)).max(px(0.0)))
        .opacity(opacity)
        .rounded(LayoutTokens::radius_sm())
        .bg(tokens.surface_item_hover)
        .border_1()
        .border_color(tokens.accent.opacity(0.32))
}

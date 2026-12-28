//! 搜索结果列表视口裁剪探针与固定行高弹簧滑动悬停高亮计算。

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use gpui_kit::base::{Spring, spring};
use gpui_kit::{
    App, IntoElement, ParentElement, Pixels, ScrollHandle, SharedString, Styled, Window, canvas,
    div, px,
};

use crate::pages::downloads::community::list::HIT_ROW_HEIGHT;
use crate::ui::theme::{LayoutTokens, ThemeTokens};

/// 视口上下预渲染缓冲行数，减少快速滚动时的短暂露白。
const OVERSCAN: usize = 3;

/// 首帧滚动容器尚未完成布局时的保守视口高度回退值（像素）。
const FALLBACK_VIEWPORT_HEIGHT: f32 = 900.0;

/// 搜索结果列表视口偏移缓存与弹簧悬停高亮快照状态。
#[derive(Default)]
pub(super) struct HitListLayout {
    /// 列表容器顶部在滚动内容坐标系中的 Y 偏移（由列表级探针测量）。
    pub(super) list_top_in_content: Option<f32>,
    /// 最近一次渲染挂载的可见行区间 `[start, end)`。
    pub(super) rendered_range: (usize, usize),
    pub(super) last_target: Option<(Pixels, Pixels)>,
    pub(super) was_hidden: bool,
    pub(super) snap_epoch: u64,
}

/// 根据滚动偏移、视口高度与列表顶部偏移计算需要挂载的可见行区间 `[start, end)`。
pub(super) fn compute_visible_range(
    total_rows: usize,
    scroll_y: f32,
    viewport_height: f32,
    list_top_in_content: f32,
) -> (usize, usize) {
    if total_rows == 0 {
        return (0, 0);
    }
    let effective_viewport_h = if viewport_height > 1.0 {
        viewport_height
    } else {
        FALLBACK_VIEWPORT_HEIGHT
    };
    let visible_top = (scroll_y - list_top_in_content).max(0.0);
    let visible_bottom = (scroll_y + effective_viewport_h - list_top_in_content).max(0.0);
    let raw_start = (visible_top / HIT_ROW_HEIGHT).floor().max(0.0) as usize;
    let raw_end = (visible_bottom / HIT_ROW_HEIGHT).ceil().max(0.0) as usize;
    let start = raw_start.saturating_sub(OVERSCAN).min(total_rows);
    let end = raw_end.saturating_add(OVERSCAN).min(total_rows).max(start);
    (start, end)
}

/// 根据当前悬停行索引与固定行高解析计算滑动背景板的弹簧位置、高度与透明度。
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
        let current = hovered_idx
            .filter(|&idx| idx < total_rows)
            .map(|idx| (px(idx as f32 * HIT_ROW_HEIGHT), px(HIT_ROW_HEIGHT)));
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

/// 渲染列表级视口探针：测量列表顶部在滚动内容中的偏移，并在可见区间变化时请求重绘。
pub(super) fn render_list_viewport_probe(
    total_rows: usize,
    scroll_handle: ScrollHandle,
    layout_rc: Rc<RefCell<HitListLayout>>,
) -> impl IntoElement {
    div().absolute().inset_0().child(
        canvas(
            move |bounds, window, _cx| {
                let viewport_bounds = scroll_handle.bounds();
                let offset_y = scroll_handle.offset().y;
                let scroll_y = f32::from(-offset_y).max(0.0);
                let viewport_h = f32::from(viewport_bounds.size.height);

                let mut layout = layout_rc.borrow_mut();
                let measured_top = if viewport_h > 1.0 {
                    f32::from((bounds.origin.y - viewport_bounds.origin.y) - offset_y).max(0.0)
                } else {
                    layout.list_top_in_content.unwrap_or(0.0)
                };
                let top_changed = layout
                    .list_top_in_content
                    .is_none_or(|prev| (prev - measured_top).abs() > 1.0);
                if top_changed {
                    layout.list_top_in_content = Some(measured_top);
                }

                let next_range =
                    compute_visible_range(total_rows, scroll_y, viewport_h, measured_top);
                if top_changed || next_range != layout.rendered_range {
                    window.request_animation_frame();
                }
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

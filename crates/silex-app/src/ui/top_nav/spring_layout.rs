//! 水平分段导航共享的布局测量与双弹簧指示器计算。

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use gpui_kit::base::{Spring, spring};
use gpui_kit::{
    App, IntoElement, ParentElement, Pixels, SharedString, Styled, Window, canvas, div, px,
};

/// 水平导航轨道及各标签项的布局坐标缓存。
#[derive(Default)]
pub(super) struct HorizontalNavLayout {
    pub(super) track_origin_x: Option<Pixels>,
    pub(super) tab_rects: Vec<Option<(Pixels, Pixels)>>,
    pub(super) last_active_idx: Option<usize>,
    pub(super) last_target: Option<(Pixels, Pixels)>,
    pub(super) moving_right: bool,
    pub(super) needs_snap: bool,
}

/// 水平双弹簧指示器的键名与物理参数配置。
pub(super) struct HorizontalSpringConfig {
    pub(super) layout_key: SharedString,
    pub(super) left_id: SharedString,
    pub(super) right_id: SharedString,
    pub(super) leading_ms: u64,
    pub(super) leading_damping: f32,
    pub(super) trailing_ms: u64,
    pub(super) trailing_damping: f32,
    pub(super) min_width_px: f32,
}

/// 计算水平液态双弹簧指示器的当前 `(left, width)`，并返回布局状态引用。
pub(super) fn compute_horizontal_spring(
    config: HorizontalSpringConfig,
    items_len: usize,
    active_idx: Option<usize>,
    window: &mut Window,
    cx: &mut App,
) -> (Rc<RefCell<HorizontalNavLayout>>, Option<(Pixels, Pixels)>) {
    let layout_state = window.use_keyed_state(config.layout_key, cx, |_, _| {
        Rc::new(RefCell::new(HorizontalNavLayout::default()))
    });
    let layout_rc = Rc::clone(layout_state.read(cx));

    let (target_rect, moving_right, needs_snap) = {
        let mut layout = layout_rc.borrow_mut();
        if layout.tab_rects.len() != items_len {
            layout.tab_rects.resize(items_len, None);
        }
        let rect = active_idx
            .and_then(|idx| layout.tab_rects.get(idx).copied().flatten())
            .and_then(|(x, w)| layout.track_origin_x.map(|ox| (x - ox, w)));
        if let Some((new_left, _)) = rect {
            if let Some((old_left, _)) = layout.last_target
                && (new_left - old_left).abs() > px(0.5)
            {
                layout.moving_right = new_left > old_left;
            }
            layout.last_target = rect;
        }
        if active_idx != layout.last_active_idx {
            layout.last_active_idx = active_idx;
        }
        let snap = std::mem::take(&mut layout.needs_snap);
        (rect, layout.moving_right, snap)
    };

    // 液态拉伸双弹簧：前缘更快更弹，后缘稍柔稍慢；标签宽度变动时立即贴合，不飞出轨道
    let (left_spring, right_spring) = if needs_snap {
        (Spring::new(Duration::ZERO), Spring::new(Duration::ZERO))
    } else {
        let leading_spring = Spring::new(Duration::from_millis(config.leading_ms))
            .with_damping(config.leading_damping);
        let trailing_spring = Spring::new(Duration::from_millis(config.trailing_ms))
            .with_damping(config.trailing_damping);
        if moving_right {
            (trailing_spring, leading_spring)
        } else {
            (leading_spring, trailing_spring)
        }
    };

    let min_w = px(config.min_width_px);
    let indicator = target_rect.map(|(to_left, to_width)| {
        let to_right = to_left + to_width;
        let anim_left = spring(config.left_id, to_left, left_spring, window, cx);
        let anim_right = spring(config.right_id, to_right, right_spring, window, cx);
        let pill_left = anim_left.min(anim_right - min_w);
        let pill_width = (anim_right - pill_left).max(min_w);
        (pill_left, pill_width)
    });

    (layout_rc, indicator)
}

/// 渲染测量内层轨道左边原点的透明画布探针（零魔法像素偏移）。
pub(super) fn render_track_origin_probe(
    layout_rc: Rc<RefCell<HorizontalNavLayout>>,
) -> impl IntoElement {
    div().absolute().inset_0().child(
        canvas(
            move |bounds, window, _cx| {
                let mut layout = layout_rc.borrow_mut();
                let changed = layout
                    .track_origin_x
                    .is_none_or(|prev| (prev - bounds.origin.x).abs() > px(0.5));
                if changed {
                    layout.track_origin_x = Some(bounds.origin.x);
                    window.request_animation_frame();
                }
            },
            |_, _, _, _| {},
        )
        .size_full(),
    )
}

/// 渲染测量单个标签项 `(origin.x, width)` 的透明画布探针。
pub(super) fn render_tab_rect_probe(
    layout_rc: Rc<RefCell<HorizontalNavLayout>>,
    idx: usize,
) -> impl IntoElement {
    div().absolute().inset_0().child(
        canvas(
            move |bounds, window, _cx| {
                let mut layout = layout_rc.borrow_mut();
                if idx >= layout.tab_rects.len() {
                    layout.tab_rects.resize(idx + 1, None);
                }
                let next = (bounds.origin.x, bounds.size.width);
                let prev = layout.tab_rects[idx];
                let changed = prev.is_none_or(|(px_x, px_w)| {
                    (px_x - next.0).abs() > px(0.5) || (px_w - next.1).abs() > px(0.5)
                });
                if changed {
                    if prev.is_some_and(|(_, px_w)| (px_w - next.1).abs() > px(0.5)) {
                        layout.needs_snap = true;
                    }
                    layout.tab_rects[idx] = Some(next);
                    window.request_animation_frame();
                }
            },
            |_, _, _, _| {},
        )
        .size_full(),
    )
}

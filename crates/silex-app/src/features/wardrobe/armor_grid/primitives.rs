//! 3D 皮肤衣柜外观工作台的滑移选中动效、分区标题与可选图标网格原语。

use std::path::PathBuf;
use std::time::Duration;

use gpui_kit::base::{Spring, spring};
use gpui_kit::{
    AnyElement, Context, FontWeight, InteractiveElement, IntoElement, ObjectFit, ParentElement,
    SharedString, StatefulInteractiveElement, Styled, StyledImage as _, Window, div, img, px,
};

use super::super::WardrobePage;
use crate::ui::theme::{LayoutTokens, SilexTheme};
use crate::ui::widgets::motion::{self, CascadeMotion};

/// 网格中单个选中项的目标几何矩形（像素）。
#[derive(Debug, Clone, Copy, Default)]
pub(in crate::features::wardrobe) struct SelectionRect {
    pub(in crate::features::wardrobe) left: f32,
    pub(in crate::features::wardrobe) top: f32,
    pub(in crate::features::wardrobe) width: f32,
    pub(in crate::features::wardrobe) height: f32,
}

/// 跨帧记录选中滑移指示器的上一有效位置与代际号。
#[derive(Default)]
struct SlidingSelectionState {
    last_rect: SelectionRect,
    had_selection: bool,
    last_scope: u64,
    snap_epoch: u64,
}

/// 计算物理弹簧驱动的 2D 滑移选中指示器 `(rect, opacity)`。
///
/// 在同一作用域内切换选项时平滑滑移；从空态首次选中或切换作用域时原地淡入，避免跨槽位飞入。
pub(in crate::features::wardrobe) fn animate_sliding_selection(
    id_prefix: &'static str,
    scope_key: u64,
    target: Option<SelectionRect>,
    window: &mut Window,
    cx: &mut Context<WardrobePage>,
) -> (SelectionRect, f32) {
    let state = window.use_keyed_state(
        SharedString::from(format!("{id_prefix}-state")),
        cx,
        |_, _| SlidingSelectionState::default(),
    );

    let (rect_target, snap_epoch, opacity_target) = {
        let mut s = state.read(cx);
        let scope_changed = s.last_scope != scope_key;
        let appearing = !s.had_selection && target.is_some();
        let needs_update = scope_changed || target.is_some() != s.had_selection || target.is_some();
        let _ = s;
        if needs_update {
            state.update(cx, |s, _| {
                if scope_changed || appearing {
                    s.snap_epoch = s.snap_epoch.wrapping_add(1);
                }
                s.last_scope = scope_key;
                if let Some(r) = target {
                    s.last_rect = r;
                    s.had_selection = true;
                } else {
                    s.had_selection = false;
                }
            });
        }
        s = state.read(cx);
        (
            s.last_rect,
            s.snap_epoch,
            if target.is_some() { 1.0_f32 } else { 0.0_f32 },
        )
    };

    let move_spring = Spring::new(Duration::from_millis(240)).with_damping(0.76);
    let left = spring(
        SharedString::from(format!("{id_prefix}-x-{snap_epoch}")),
        rect_target.left,
        move_spring,
        window,
        cx,
    );
    let top = spring(
        SharedString::from(format!("{id_prefix}-y-{snap_epoch}")),
        rect_target.top,
        move_spring,
        window,
        cx,
    );
    let width = spring(
        SharedString::from(format!("{id_prefix}-w-{snap_epoch}")),
        rect_target.width,
        move_spring,
        window,
        cx,
    );
    let height = spring(
        SharedString::from(format!("{id_prefix}-h-{snap_epoch}")),
        rect_target.height,
        move_spring,
        window,
        cx,
    );
    let opacity = spring(
        SharedString::from(format!("{id_prefix}-op")),
        opacity_target,
        Spring::new(Duration::from_millis(180)).with_damping(0.88),
        window,
        cx,
    )
    .clamp(0.0, 1.0);

    (
        SelectionRect {
            left,
            top,
            width,
            height,
        },
        opacity,
    )
}

/// 渲染分区小标题。
pub(in crate::features::wardrobe) fn render_section_title(
    title: String,
    cx: &Context<WardrobePage>,
) -> AnyElement {
    let tokens = SilexTheme::tokens(cx);
    div()
        .text_size(px(11.0))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(tokens.text_secondary)
        .child(title)
        .into_any_element()
}

/// 网格分行与按行错峰入场动效配置。
pub(in crate::features::wardrobe) struct GridLayoutSpec {
    pub(in crate::features::wardrobe) cols: usize,
    pub(in crate::features::wardrobe) gap: gpui_kit::Pixels,
    pub(in crate::features::wardrobe) motion_prefix: &'static str,
    pub(in crate::features::wardrobe) motion_key: u64,
    /// `true` 时末行不足列数填充透明占位保持列宽对齐；`false` 时末行卡片等宽铺满整行。
    pub(in crate::features::wardrobe) pad_last_row: bool,
}

/// 按固定列数分行并附带按行错峰瀑布流弹性入场。
pub(in crate::features::wardrobe) fn render_animated_grid(
    items: Vec<AnyElement>,
    spec: &GridLayoutSpec,
    window: &mut Window,
    cx: &mut Context<WardrobePage>,
) -> AnyElement {
    let mut rows = Vec::new();
    let mut iter = items.into_iter();
    let mut row_idx = 0usize;
    loop {
        let mut row_items = Vec::with_capacity(spec.cols);
        for _ in 0..spec.cols {
            if let Some(item) = iter.next() {
                row_items.push(item);
            } else {
                break;
            }
        }
        if row_items.is_empty() {
            break;
        }
        if spec.pad_last_row {
            while row_items.len() < spec.cols {
                row_items.push(div().flex_1().min_w_0().into_any_element());
            }
        }
        let (opacity, offset_y) = motion::cascade_row_entrance(
            spec.motion_prefix,
            spec.motion_key,
            row_idx,
            CascadeMotion::new(26, 9.0),
            window,
            cx,
        );
        rows.push(
            div()
                .w_full()
                .mt(offset_y)
                .opacity(opacity)
                .flex()
                .flex_row()
                .items_stretch()
                .gap(spec.gap)
                .children(row_items),
        );
        row_idx += 1;
    }

    div()
        .w_full()
        .flex()
        .flex_col()
        .gap(spec.gap)
        .children(rows)
        .into_any_element()
}

/// 可选纯图标网格卡片的渲染配置。
pub(in crate::features::wardrobe) struct TileSpec<'a> {
    pub(in crate::features::wardrobe) id: (&'static str, usize),
    pub(in crate::features::wardrobe) icon_path: Option<PathBuf>,
    pub(in crate::features::wardrobe) fallback_id: &'a str,
    pub(in crate::features::wardrobe) selected: bool,
    pub(in crate::features::wardrobe) tile_height: f32,
    pub(in crate::features::wardrobe) base_icon_size: f32,
    pub(in crate::features::wardrobe) selected_icon_boost: f32,
    pub(in crate::features::wardrobe) fallback_font_size: f32,
}

/// 渲染可选纯图标方块（选中态透明化底框以透出底层弹簧滑移高亮框，同时驱动图标微幅弹性放大与抬升）。
pub(in crate::features::wardrobe) fn render_selectable_tile(
    spec: &TileSpec<'_>,
    on_click: impl Fn(&gpui_kit::ClickEvent, &mut Window, &mut gpui_kit::App) + 'static,
    window: &mut Window,
    cx: &mut Context<WardrobePage>,
) -> AnyElement {
    let tokens = SilexTheme::tokens(cx);
    let short_fallback: String = spec.fallback_id.chars().take(3).collect();
    let selected = spec.selected;
    let pop_t = spring(
        SharedString::from(format!("{}-pop-{}", spec.id.0, spec.id.1)),
        if selected { 1.0_f32 } else { 0.0_f32 },
        Spring::new(Duration::from_millis(210)).with_damping(0.72),
        window,
        cx,
    )
    .clamp(0.0, 1.15);
    let icon_size = spec.base_icon_size + spec.selected_icon_boost * pop_t;
    let icon_lift = -1.5 * pop_t;
    let transparent = tokens.accent.opacity(0.0);

    div()
        .id(spec.id)
        .flex_1()
        .min_w_0()
        .h(px(spec.tile_height))
        .rounded(LayoutTokens::radius_sm())
        .border_1()
        .border_color(if selected {
            transparent
        } else {
            tokens.border_subtle
        })
        .bg(if selected {
            transparent
        } else {
            tokens.surface_card
        })
        .cursor_pointer()
        .hover(move |s| {
            if selected {
                s
            } else {
                s.bg(tokens.surface_item_hover)
                    .border_color(tokens.border_strong)
            }
        })
        .active(move |s| s.bg(tokens.accent_soft).border_color(tokens.accent))
        .on_click(on_click)
        .flex()
        .items_center()
        .justify_center()
        .child(
            div().mt(px(icon_lift)).child(match spec.icon_path.clone() {
                Some(path) => img(path)
                    .w(px(icon_size))
                    .h(px(icon_size))
                    .object_fit(ObjectFit::Contain)
                    .into_any_element(),
                None => div()
                    .text_size(px(spec.fallback_font_size))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(if selected {
                        tokens.accent
                    } else {
                        tokens.text_secondary
                    })
                    .child(short_fallback)
                    .into_any_element(),
            }),
        )
        .into_any_element()
}

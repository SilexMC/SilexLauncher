//! 3D 皮肤衣柜盔甲槽位、2×3 材质与皮革 16 色染料网格组件。

pub(super) mod primitives;

use std::path::PathBuf;
use std::time::Duration;

use gpui_kit::assets::IconName;
use gpui_kit::base::{Spring, spring};
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::{Disableable as _, Icon, Sizable as _};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, FontWeight, InteractiveElement, IntoElement, ObjectFit, ParentElement,
    Rgba, SharedString, StatefulInteractiveElement, Styled, StyledImage as _, Window, div, img, px,
};
use rust_i18n::t;
use silex_core::skin::{ArmorCatalog, ArmorMaterialEntry};
use silex_skin::ArmorSlot;

use self::primitives::{
    GridLayoutSpec, SelectionRect, TileSpec, animate_sliding_selection, render_animated_grid,
    render_section_title, render_selectable_tile,
};
use super::WardrobePage;
use super::armor::{HIDDEN_ARMOR_MATERIALS, LEATHER_DYE_PRESETS, slot_index};
use crate::ui::theme::{LayoutTokens, SilexTheme};
use crate::ui::widgets::motion::{self, EntranceMotion};

/// 材质卡片每行列数（6 种核心材质统一构成 2×3 对称网格）。
const MATERIAL_GRID_COLS: usize = 3;
/// 材质卡片高度（像素）。
const MATERIAL_CARD_HEIGHT: f32 = 54.0;
/// 材质卡片间距（像素）。
const MATERIAL_GRID_GAP: f32 = 6.0;
/// 皮革染色 16 色标准圆点每行列数（构成 2×8 对称色板）。
const DYE_GRID_COLS: usize = 8;
/// 皮革染色圆点直径（像素，取偶数避免半像素取整偏移）。
const DYE_DOT_SIZE: f32 = 22.0;
/// 皮革染色圆点行间距（像素，确保两行蓝圈之间保留 2px 清晰间距）。
const DYE_ROW_GAP: f32 = 8.0;
/// 皮革染色外圈滑移选中环单边留白（像素）。
const DYE_RING_PAD: f32 = 3.0;

/// 根据色板可用内容宽度与 `0..16` 染料索引计算滑移选中环的目标几何矩形。
fn compute_dye_ring_rect(inner_w: f32, idx: usize) -> SelectionRect {
    let ring_size = DYE_DOT_SIZE + DYE_RING_PAD * 2.0;
    let col_w = inner_w / DYE_GRID_COLS as f32;
    let col = idx % DYE_GRID_COLS;
    let row = idx / DYE_GRID_COLS;
    SelectionRect {
        left: col as f32 * col_w + (col_w - ring_size) * 0.5,
        top: row as f32 * (DYE_DOT_SIZE + DYE_ROW_GAP),
        width: ring_size,
        height: ring_size,
    }
}

/// 渲染 4 个紧凑装备槽位方块行（带底部物理弹簧滑移指示条）。
pub(super) fn render_slot_tabs(
    page: &WardrobePage,
    catalog: &ArmorCatalog,
    inner_w: f32,
    window: &mut Window,
    cx: &mut Context<WardrobePage>,
) -> AnyElement {
    let tokens = SilexTheme::tokens(cx);
    let active_idx = slot_index(page.armor.active_slot);
    let slot_t = spring(
        "wardrobe-armor-slot-indicator",
        active_idx as f32,
        Spring::new(Duration::from_millis(260)).with_damping(0.75),
        window,
        cx,
    )
    .clamp(0.0, 3.0);
    let slot_gap = 6.0_f32;
    let slot_w = ((inner_w - slot_gap * 3.0) * 0.25).max(40.0);
    let bar_w = (slot_w * 0.56).max(20.0);
    let bar_left = slot_t * (slot_w + slot_gap) + (slot_w - bar_w) * 0.5;

    let mut tabs = Vec::with_capacity(4);

    for slot_kind in ArmorSlot::ALL {
        let idx = slot_index(slot_kind);
        let is_selected = page.armor.active_slot == slot_kind;
        let equipped_icon: Option<PathBuf> = page.armor.slots[idx]
            .material_id
            .as_deref()
            .and_then(|mat_id| catalog.materials.iter().find(|m| m.id == mat_id))
            .and_then(|mat| mat.slot_icons[idx].clone());
        let has_equipped = page.armor.slots[idx].material_id.is_some();

        let label = match slot_kind {
            ArmorSlot::Helmet => t!("wardrobe.armor_slot_helmet").to_string(),
            ArmorSlot::Chestplate => t!("wardrobe.armor_slot_chestplate").to_string(),
            ArmorSlot::Leggings => t!("wardrobe.armor_slot_leggings").to_string(),
            ArmorSlot::Boots => t!("wardrobe.armor_slot_boots").to_string(),
        };

        tabs.push(
            div()
                .id(("wardrobe-armor-slot", idx))
                .flex_1()
                .min_w_0()
                .py(px(5.0))
                .px(px(4.0))
                .rounded(LayoutTokens::radius_sm())
                .border_1()
                .border_color(if is_selected {
                    tokens.accent
                } else {
                    tokens.border_subtle
                })
                .bg(if is_selected {
                    tokens.accent_soft
                } else {
                    tokens.surface_card
                })
                .cursor_pointer()
                .hover(move |s| {
                    if is_selected {
                        s
                    } else {
                        s.bg(tokens.surface_item_hover)
                            .border_color(tokens.border_strong)
                    }
                })
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.select_armor_slot(slot_kind, cx);
                }))
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(px(2.0))
                .child(
                    div()
                        .mt(if is_selected { px(-1.0) } else { px(0.0) })
                        .child(match equipped_icon {
                            Some(path) => img(path)
                                .w(px(20.0))
                                .h(px(20.0))
                                .object_fit(ObjectFit::Contain)
                                .into_any_element(),
                            None => div()
                                .w(px(20.0))
                                .h(px(20.0))
                                .rounded(LayoutTokens::radius_xs())
                                .border_1()
                                .border_color(if is_selected {
                                    tokens.accent
                                } else {
                                    tokens.border_subtle
                                })
                                .flex()
                                .items_center()
                                .justify_center()
                                .text_size(px(10.0))
                                .text_color(tokens.text_muted)
                                .child("-")
                                .into_any_element(),
                        }),
                )
                .child(
                    div()
                        .text_size(px(10.0))
                        .font_weight(if is_selected || has_equipped {
                            FontWeight::SEMIBOLD
                        } else {
                            FontWeight::MEDIUM
                        })
                        .text_color(if is_selected {
                            tokens.accent
                        } else if has_equipped {
                            tokens.text_primary
                        } else {
                            tokens.text_muted
                        })
                        .truncate()
                        .child(label),
                ),
        );
    }

    div()
        .relative()
        .w_full()
        .pb(px(4.0))
        .child(
            div()
                .w_full()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(slot_gap))
                .children(tabs),
        )
        .child(
            div()
                .absolute()
                .bottom(px(0.0))
                .left(px(bar_left))
                .w(px(bar_w))
                .h(px(2.0))
                .rounded(LayoutTokens::radius_pill())
                .bg(tokens.accent),
        )
        .into_any_element()
}

/// 渲染盔甲材质纯图标 2×3 网格（同件再点即脱下）、居左「附魔流光」开关以及皮革 16 色染料色板。
pub(super) fn render_material_section(
    page: &WardrobePage,
    catalog: &ArmorCatalog,
    active_mat: Option<&ArmorMaterialEntry>,
    inner_w: f32,
    window: &mut Window,
    cx: &mut Context<WardrobePage>,
) -> AnyElement {
    let tokens = SilexTheme::tokens(cx);
    let active_slot = page.armor.active_slot;
    let active_idx = slot_index(active_slot);
    let selected_mat_id = page.armor.active_selection().material_id.as_deref();
    let has_equipped = active_mat.is_some();
    let enchanted = page.armor.active_selection().enchanted && has_equipped;

    let visible_materials: Vec<&ArmorMaterialEntry> = catalog
        .materials
        .iter()
        .filter(|mat| {
            !HIDDEN_ARMOR_MATERIALS.contains(&mat.id.as_str())
                && (!mat.helmet_only || active_slot == ArmorSlot::Helmet)
        })
        .collect();

    let selected_grid_idx =
        selected_mat_id.and_then(|id| visible_materials.iter().position(|mat| mat.id == id));
    let cell_w = ((inner_w - MATERIAL_GRID_GAP * (MATERIAL_GRID_COLS as f32 - 1.0))
        / MATERIAL_GRID_COLS as f32)
        .max(40.0);
    let highlight_target = selected_grid_idx.map(|idx| {
        let col = idx % MATERIAL_GRID_COLS;
        let row = idx / MATERIAL_GRID_COLS;
        SelectionRect {
            left: col as f32 * (cell_w + MATERIAL_GRID_GAP),
            top: row as f32 * (MATERIAL_CARD_HEIGHT + MATERIAL_GRID_GAP),
            width: cell_w,
            height: MATERIAL_CARD_HEIGHT,
        }
    });
    let (sel_rect, sel_opacity) = animate_sliding_selection(
        "wardrobe-mat-sel",
        active_idx as u64,
        highlight_target,
        window,
        cx,
    );

    let mut tiles = Vec::with_capacity(visible_materials.len());
    for (idx, mat) in visible_materials.iter().enumerate() {
        let is_selected = selected_mat_id == Some(mat.id.as_str());
        let icon_path = mat.slot_icons[active_idx]
            .clone()
            .or_else(|| mat.slot_icons[0].clone());
        let mat_id = mat.id.clone();
        tiles.push(render_selectable_tile(
            &TileSpec {
                id: ("wardrobe-armor-mat", idx),
                icon_path,
                fallback_id: &mat.id,
                selected: is_selected,
                tile_height: MATERIAL_CARD_HEIGHT,
                base_icon_size: 32.0,
                selected_icon_boost: 3.0,
                fallback_font_size: 11.0,
            },
            cx.listener(move |this, _, _, cx| {
                this.toggle_armor_material(mat_id.clone(), cx);
            }),
            window,
            cx,
        ));
    }

    let show_dye_palette = active_mat.is_some_and(|m| m.dyeable);

    let grid_with_highlight = div()
        .relative()
        .w_full()
        .when(sel_opacity > 0.01, |container| {
            container.child(
                div()
                    .absolute()
                    .left(px(sel_rect.left))
                    .top(px(sel_rect.top))
                    .w(px(sel_rect.width))
                    .h(px(sel_rect.height))
                    .opacity(sel_opacity)
                    .rounded(LayoutTokens::radius_sm())
                    .bg(tokens.accent_soft)
                    .border_1()
                    .border_color(tokens.accent),
            )
        })
        .child(render_animated_grid(
            tiles,
            &GridLayoutSpec {
                cols: MATERIAL_GRID_COLS,
                gap: px(MATERIAL_GRID_GAP),
                motion_prefix: "wardrobe-mat-row",
                motion_key: page.armor.content_epoch,
                pad_last_row: true,
            },
            window,
            cx,
        ));

    div()
        .w_full()
        .flex()
        .flex_col()
        .gap(px(8.0))
        .child(grid_with_highlight)
        .child(
            div().w_full().flex().flex_row().items_center().child(
                Button::new("wardrobe-armor-enchanted")
                    .xsmall()
                    .disabled(!has_equipped)
                    .when(enchanted, ButtonVariants::primary)
                    .when(!enchanted, ButtonVariants::ghost)
                    .icon(IconName::Sparkles)
                    .label(t!("wardrobe.armor_enchanted").to_string())
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.toggle_armor_enchanted(cx);
                    })),
            ),
        )
        .when(show_dye_palette, |section| {
            section.child(render_leather_dye_row(page, inner_w, window, cx))
        })
        .into_any_element()
}

/// 渲染皮革盔甲全部 16 种 Minecraft 原版染料 2×8 圆点色板（附带物理弹簧滑移外环与对勾弹出动效）。
fn render_leather_dye_row(
    page: &WardrobePage,
    inner_w: f32,
    window: &mut Window,
    cx: &mut Context<WardrobePage>,
) -> AnyElement {
    let tokens = SilexTheme::tokens(cx);
    let active_idx = slot_index(page.armor.active_slot);
    let current_color = page.armor.active_selection().leather_color;
    let (palette_opacity, palette_y) = motion::keyed_entrance(
        "wardrobe-armor-dye-palette",
        (page.armor.active_slot, page.armor.content_epoch),
        EntranceMotion::new(12.0, 260),
        window,
        cx,
    );

    let selected_dye_idx = current_color.and_then(|rgb| {
        LEATHER_DYE_PRESETS
            .iter()
            .position(|(_, preset)| *preset == rgb)
    });
    let ring_target = selected_dye_idx.map(|idx| compute_dye_ring_rect(inner_w, idx));
    let (ring_rect, ring_opacity) = animate_sliding_selection(
        "wardrobe-dye-sel",
        active_idx as u64,
        ring_target,
        window,
        cx,
    );

    let mut rows = Vec::new();
    for chunk in LEATHER_DYE_PRESETS.chunks(DYE_GRID_COLS) {
        let mut dots = Vec::with_capacity(DYE_GRID_COLS);
        for (offset, (_, rgb)) in chunk.iter().enumerate() {
            let color = *rgb;
            let idx = rows.len() * DYE_GRID_COLS + offset;
            let is_selected = current_color == Some(color);
            let check_t = spring(
                SharedString::from(format!("wardrobe-dye-chk-{idx}")),
                if is_selected { 1.0_f32 } else { 0.0_f32 },
                Spring::new(Duration::from_millis(200)).with_damping(0.72),
                window,
                cx,
            )
            .clamp(0.0, 1.0);
            let fill = Rgba {
                r: f32::from(color[0]) / 255.0,
                g: f32::from(color[1]) / 255.0,
                b: f32::from(color[2]) / 255.0,
                a: 1.0,
            };
            let luma = 0.299 * f32::from(color[0])
                + 0.587 * f32::from(color[1])
                + 0.114 * f32::from(color[2]);
            let check_color = if luma > 165.0 {
                Rgba {
                    r: 0.10,
                    g: 0.10,
                    b: 0.12,
                    a: 1.0,
                }
            } else {
                Rgba {
                    r: 1.0,
                    g: 1.0,
                    b: 1.0,
                    a: 1.0,
                }
            };
            let dot = div()
                .id(("wardrobe-armor-dye", idx))
                .w(px(DYE_DOT_SIZE))
                .h(px(DYE_DOT_SIZE))
                .rounded(LayoutTokens::radius_pill())
                .bg(fill)
                .border_1()
                .border_color(tokens.border_card)
                .cursor_pointer()
                .hover(move |s| {
                    if is_selected {
                        s
                    } else {
                        s.border_color(tokens.text_strong)
                    }
                })
                .flex()
                .items_center()
                .justify_center()
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.toggle_armor_leather_color(color, cx);
                }))
                .when(check_t > 0.05, |el| {
                    el.child(
                        div().opacity(check_t).child(
                            Icon::new(IconName::Check)
                                .size(px(6.0 + 4.5 * check_t))
                                .text_color(check_color),
                        ),
                    )
                });
            dots.push(
                div()
                    .flex_1()
                    .h(px(DYE_DOT_SIZE))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(dot),
            );
        }
        rows.push(
            div()
                .w_full()
                .flex()
                .flex_row()
                .items_center()
                .children(dots),
        );
    }

    div()
        .w_full()
        .mt(palette_y)
        .opacity(palette_opacity)
        .flex()
        .flex_col()
        .gap(px(5.0))
        .child(render_section_title(
            t!("wardrobe.armor_section_dye").to_string(),
            cx,
        ))
        .child(
            div()
                .relative()
                .w_full()
                .py(px(DYE_RING_PAD))
                .when(ring_opacity > 0.01, |container| {
                    container.child(
                        div()
                            .absolute()
                            .left(px(ring_rect.left))
                            .top(px(ring_rect.top))
                            .w(px(ring_rect.width))
                            .h(px(ring_rect.height))
                            .opacity(ring_opacity)
                            .rounded(LayoutTokens::radius_pill())
                            .border_2()
                            .border_color(tokens.accent),
                    )
                })
                .child(
                    div()
                        .w_full()
                        .flex()
                        .flex_col()
                        .gap(px(DYE_ROW_GAP))
                        .children(rows),
                ),
        )
        .into_any_element()
}

#[cfg(test)]
#[path = "../../../tests/unit/features/wardrobe/armor_grid.rs"]
mod tests;

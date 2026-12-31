//! 3D 皮肤衣柜外观工作台的纹饰图案（6×3）与纹饰材料（6+5）网格组件。

use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, FontWeight, InteractiveElement as _, IntoElement, ParentElement,
    SharedString, StatefulInteractiveElement as _, Styled, Window, div, px,
};
use rust_i18n::t;
use silex_core::skin::{ArmorCatalog, ArmorTrimMaterialEntry};

use super::WardrobePage;
use super::armor::{TRIM_MATERIAL_FIRST_ROW, TRIM_MATERIAL_SECOND_ROW, slot_index};
use super::armor_grid::primitives::{
    GridLayoutSpec, SelectionRect, TileSpec, animate_sliding_selection, render_animated_grid,
    render_section_title, render_selectable_tile,
};
use crate::ui::theme::{LayoutTokens, SilexTheme};
use crate::ui::widgets::motion::{self, CascadeMotion, EntranceMotion};

/// 纹饰图案与纹饰材料每行列数（18 种原版图案构成 6×3 完整满格，11 种材料构成 6+5 铺满两行）。
const TRIM_GRID_COLS: usize = 6;
/// 纹饰方块高度（像素）。
const TRIM_TILE_HEIGHT: f32 = 42.0;
/// 纹饰方块间距（像素）。
const TRIM_GRID_GAP: f32 = 5.0;

/// 渲染纹饰图案 6×3 满格错峰矩阵（附带 2D 弹簧滑移选中框，再次点击已选图案即取消纹饰）。
pub(super) fn render_trim_pattern_section(
    page: &WardrobePage,
    catalog: &ArmorCatalog,
    inner_w: f32,
    window: &mut Window,
    cx: &mut Context<WardrobePage>,
) -> AnyElement {
    let tokens = SilexTheme::tokens(cx);
    let active_idx = slot_index(page.armor.active_slot);
    let selected_pat = page.armor.active_selection().trim_pattern_id.as_deref();

    let cell_w = ((inner_w - TRIM_GRID_GAP * (TRIM_GRID_COLS as f32 - 1.0))
        / TRIM_GRID_COLS as f32)
        .max(24.0);
    let selected_pat_idx =
        selected_pat.and_then(|id| catalog.trim_patterns.iter().position(|pat| pat.id == id));
    let highlight_target = selected_pat_idx.map(|idx| {
        let col = idx % TRIM_GRID_COLS;
        let row = idx / TRIM_GRID_COLS;
        SelectionRect {
            left: col as f32 * (cell_w + TRIM_GRID_GAP),
            top: row as f32 * (TRIM_TILE_HEIGHT + TRIM_GRID_GAP),
            width: cell_w,
            height: TRIM_TILE_HEIGHT,
        }
    });
    let (sel_rect, sel_opacity) = animate_sliding_selection(
        "wardrobe-trim-pat-sel",
        active_idx as u64,
        highlight_target,
        window,
        cx,
    );

    let mut tiles = Vec::with_capacity(catalog.trim_patterns.len());
    for (idx, pat) in catalog.trim_patterns.iter().enumerate() {
        let is_selected = selected_pat == Some(pat.id.as_str());
        let pat_id = pat.id.clone();
        let tile = render_selectable_tile(
            &TileSpec {
                id: ("wardrobe-armor-trim-pat", idx),
                icon_path: pat.icon_path.clone(),
                fallback_id: &pat.id,
                selected: is_selected,
                tile_height: TRIM_TILE_HEIGHT,
                base_icon_size: 26.0,
                selected_icon_boost: 3.0,
                fallback_font_size: 9.5,
            },
            cx.listener(move |this, _, _, cx| {
                this.toggle_armor_trim_pattern(pat_id.as_str(), cx);
            }),
            window,
            cx,
        );
        tiles.push(
            div()
                .id(("wardrobe-armor-trim-pat-hover", idx))
                .flex_1()
                .min_w_0()
                .on_hover(cx.listener(move |this, hovered, _, cx| {
                    this.set_hovered_trim_pattern(idx, *hovered, cx);
                }))
                .child(tile)
                .into_any_element(),
        );
    }

    // 上方弹簧浮动纹饰名称气泡：悬停时上浮淡入，在图标间移动时平滑滑移，不遮挡鼠标指针
    let last_tip_label = window.use_keyed_state(
        SharedString::from("wardrobe-trim-hover-label"),
        cx,
        |_, _| SharedString::default(),
    );
    let hover_target = page
        .armor
        .hovered_trim_pattern
        .and_then(|idx| catalog.trim_patterns.get(idx).map(|pat| (idx, pat)))
        .map(|(idx, pat)| {
            let label = trim_pattern_label(&pat.id);
            if *last_tip_label.read(cx) != label {
                last_tip_label.update(cx, |s, _| *s = label.clone());
            }
            let char_units: f32 = label
                .chars()
                .map(|ch| if ch.is_ascii() { 7.0 } else { 12.5 })
                .sum();
            let bubble_w = (char_units + 20.0).clamp(66.0, inner_w);
            let bubble_h = 24.0_f32;
            let col = idx % TRIM_GRID_COLS;
            let row = idx / TRIM_GRID_COLS;
            let center_x = col as f32 * (cell_w + TRIM_GRID_GAP) + cell_w * 0.5;
            let left = (center_x - bubble_w * 0.5).clamp(0.0, (inner_w - bubble_w).max(0.0));
            let top = row as f32 * (TRIM_TILE_HEIGHT + TRIM_GRID_GAP) - bubble_h - 6.0;
            SelectionRect {
                left,
                top,
                width: bubble_w,
                height: bubble_h,
            }
        });
    let (tip_rect, tip_opacity) = animate_sliding_selection(
        "wardrobe-trim-hover-tip",
        active_idx as u64,
        hover_target,
        window,
        cx,
    );
    let tip_label = last_tip_label.read(cx).clone();

    div()
        .w_full()
        .flex()
        .flex_col()
        .gap(px(6.0))
        .child(render_section_title(
            t!("wardrobe.armor_section_trim_pattern").to_string(),
            cx,
        ))
        .child(
            div()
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
                        cols: TRIM_GRID_COLS,
                        gap: px(TRIM_GRID_GAP),
                        motion_prefix: "wardrobe-trim-pat-row",
                        motion_key: page.armor.content_epoch,
                        pad_last_row: false,
                    },
                    window,
                    cx,
                ))
                .when(tip_opacity > 0.01 && !tip_label.is_empty(), |container| {
                    let lift_y = (1.0 - tip_opacity) * 6.0;
                    container.child(
                        div()
                            .absolute()
                            .left(px(tip_rect.left))
                            .top(px(tip_rect.top + lift_y))
                            .w(px(tip_rect.width))
                            .h(px(tip_rect.height))
                            .opacity(tip_opacity)
                            .rounded(LayoutTokens::radius_xs())
                            .bg(tokens.surface_card_elevated)
                            .border_1()
                            .border_color(tokens.border_strong)
                            .shadow(tokens.shadow_popover())
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_size(px(11.5))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(tokens.text_strong)
                            .child(tip_label),
                    )
                }),
        )
        .into_any_element()
}

/// 渲染纹饰材料铺满两行网格（上排：红石、青金石、树脂砖、铜锭、铁锭、下界合金锭；下排：石英、紫水晶、绿宝石、钻石、金锭）。
pub(super) fn render_trim_material_section(
    page: &WardrobePage,
    catalog: &ArmorCatalog,
    inner_w: f32,
    window: &mut Window,
    cx: &mut Context<WardrobePage>,
) -> AnyElement {
    let tokens = SilexTheme::tokens(cx);
    let active_idx = slot_index(page.armor.active_slot);
    let selected_mat = page.armor.active_selection().trim_material_id.as_deref();
    let pattern_key = page.armor.active_selection().trim_pattern_id.is_some();

    let mut first_row_entries: Vec<&ArmorTrimMaterialEntry> =
        Vec::with_capacity(TRIM_MATERIAL_FIRST_ROW.len());
    for target_id in TRIM_MATERIAL_FIRST_ROW {
        if let Some(mat) = catalog
            .trim_materials
            .iter()
            .find(|m| m.id.as_str() == *target_id)
        {
            first_row_entries.push(mat);
        }
    }
    for mat in &catalog.trim_materials {
        let id = mat.id.as_str();
        if !TRIM_MATERIAL_FIRST_ROW.contains(&id) && !TRIM_MATERIAL_SECOND_ROW.contains(&id) {
            first_row_entries.push(mat);
        }
    }

    let mut second_row_entries: Vec<&ArmorTrimMaterialEntry> =
        Vec::with_capacity(TRIM_MATERIAL_SECOND_ROW.len());
    for target_id in TRIM_MATERIAL_SECOND_ROW {
        if let Some(mat) = catalog
            .trim_materials
            .iter()
            .find(|m| m.id.as_str() == *target_id)
        {
            second_row_entries.push(mat);
        }
    }

    let highlight_target = selected_mat.and_then(|sel_id| {
        if let Some(col) = first_row_entries.iter().position(|m| m.id == sel_id) {
            let n = first_row_entries.len().max(1) as f32;
            let cell_w = ((inner_w - TRIM_GRID_GAP * (n - 1.0)) / n).max(24.0);
            Some(SelectionRect {
                left: col as f32 * (cell_w + TRIM_GRID_GAP),
                top: 0.0,
                width: cell_w,
                height: TRIM_TILE_HEIGHT,
            })
        } else if let Some(col) = second_row_entries.iter().position(|m| m.id == sel_id) {
            let n = second_row_entries.len().max(1) as f32;
            let cell_w = ((inner_w - TRIM_GRID_GAP * (n - 1.0)) / n).max(24.0);
            let top = if first_row_entries.is_empty() {
                0.0
            } else {
                TRIM_TILE_HEIGHT + TRIM_GRID_GAP
            };
            Some(SelectionRect {
                left: col as f32 * (cell_w + TRIM_GRID_GAP),
                top,
                width: cell_w,
                height: TRIM_TILE_HEIGHT,
            })
        } else {
            None
        }
    });
    let (sel_rect, sel_opacity) = animate_sliding_selection(
        "wardrobe-trim-mat-sel",
        active_idx as u64,
        highlight_target,
        window,
        cx,
    );

    let mut first_row_tiles = Vec::with_capacity(first_row_entries.len());
    for (order_idx, mat) in first_row_entries.iter().enumerate() {
        let is_selected = selected_mat == Some(mat.id.as_str());
        let mat_id = mat.id.clone();
        first_row_tiles.push(render_selectable_tile(
            &TileSpec {
                id: ("wardrobe-armor-trim-mat-r1", order_idx),
                icon_path: mat.icon_path.clone(),
                fallback_id: &mat.id,
                selected: is_selected,
                tile_height: TRIM_TILE_HEIGHT,
                base_icon_size: 26.0,
                selected_icon_boost: 3.0,
                fallback_font_size: 9.5,
            },
            cx.listener(move |this, _, _, cx| {
                this.select_armor_trim_material(mat_id.clone(), cx);
            }),
            window,
            cx,
        ));
    }

    let mut second_row_tiles = Vec::with_capacity(second_row_entries.len());
    for (order_idx, mat) in second_row_entries.iter().enumerate() {
        let is_selected = selected_mat == Some(mat.id.as_str());
        let mat_id = mat.id.clone();
        second_row_tiles.push(render_selectable_tile(
            &TileSpec {
                id: ("wardrobe-armor-trim-mat-r2", order_idx),
                icon_path: mat.icon_path.clone(),
                fallback_id: &mat.id,
                selected: is_selected,
                tile_height: TRIM_TILE_HEIGHT,
                base_icon_size: 26.0,
                selected_icon_boost: 3.0,
                fallback_font_size: 9.5,
            },
            cx.listener(move |this, _, _, cx| {
                this.select_armor_trim_material(mat_id.clone(), cx);
            }),
            window,
            cx,
        ));
    }

    let anim_key = (page.armor.content_epoch, pattern_key);
    let mut rows = Vec::new();
    if !first_row_tiles.is_empty() {
        let (opacity, offset_y) = motion::cascade_row_entrance(
            "wardrobe-trim-mat-row",
            anim_key,
            0,
            CascadeMotion::new(34, 10.0),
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
                .gap(px(TRIM_GRID_GAP))
                .children(first_row_tiles),
        );
    }
    if !second_row_tiles.is_empty() {
        let (opacity, offset_y) = motion::cascade_row_entrance(
            "wardrobe-trim-mat-row",
            anim_key,
            1,
            CascadeMotion::new(34, 10.0),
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
                .gap(px(TRIM_GRID_GAP))
                .children(second_row_tiles),
        );
    }

    let (title_opacity, title_y) = motion::keyed_entrance(
        "wardrobe-trim-mat-title",
        anim_key,
        EntranceMotion::new(8.0, 240),
        window,
        cx,
    );

    div()
        .w_full()
        .flex()
        .flex_col()
        .gap(px(6.0))
        .child(
            div()
                .mt(title_y)
                .opacity(title_opacity)
                .child(render_section_title(
                    t!("wardrobe.armor_section_trim_material").to_string(),
                    cx,
                )),
        )
        .child(
            div()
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
                .child(
                    div()
                        .w_full()
                        .flex()
                        .flex_col()
                        .gap(px(TRIM_GRID_GAP))
                        .children(rows),
                ),
        )
        .into_any_element()
}

/// 将纹饰图案 ID 映射为简洁的本地化模板名称（如「牧民模板」）。
fn trim_pattern_label(id: &str) -> SharedString {
    match id {
        "bolt" => t!("wardrobe.trim_pattern_bolt").to_string().into(),
        "coast" => t!("wardrobe.trim_pattern_coast").to_string().into(),
        "dune" => t!("wardrobe.trim_pattern_dune").to_string().into(),
        "eye" => t!("wardrobe.trim_pattern_eye").to_string().into(),
        "flow" => t!("wardrobe.trim_pattern_flow").to_string().into(),
        "host" => t!("wardrobe.trim_pattern_host").to_string().into(),
        "raiser" => t!("wardrobe.trim_pattern_raiser").to_string().into(),
        "rib" => t!("wardrobe.trim_pattern_rib").to_string().into(),
        "sentry" => t!("wardrobe.trim_pattern_sentry").to_string().into(),
        "shaper" => t!("wardrobe.trim_pattern_shaper").to_string().into(),
        "silence" => t!("wardrobe.trim_pattern_silence").to_string().into(),
        "snout" => t!("wardrobe.trim_pattern_snout").to_string().into(),
        "spire" => t!("wardrobe.trim_pattern_spire").to_string().into(),
        "tide" => t!("wardrobe.trim_pattern_tide").to_string().into(),
        "vex" => t!("wardrobe.trim_pattern_vex").to_string().into(),
        "ward" => t!("wardrobe.trim_pattern_ward").to_string().into(),
        "wayfinder" => t!("wardrobe.trim_pattern_wayfinder").to_string().into(),
        "wild" => t!("wardrobe.trim_pattern_wild").to_string().into(),
        _ => id.to_string().into(),
    }
}

//! 3D 皮肤衣柜舞台侧边角色槽位与 `[+]` 人形剪影组件。

use std::collections::HashMap;
use std::path::PathBuf;

use gpui_kit::assets::IconName;
use gpui_kit::component::Icon;
use gpui_kit::{
    AnyElement, Context, InteractiveElement, IntoElement, ObjectFit, ParentElement, SharedString,
    StatefulInteractiveElement, Styled, StyledImage as _, div, img, px,
};
use rust_i18n::t;
use silex_core::skin::SavedSkin;

use super::WardrobePage;
use crate::ui::theme::{LayoutTokens, SilexTheme};

/// 槽位景深等级（`0` 空态大主角，`1` 近侧配角，`2` 远侧配角）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum SlotDepth {
    HeroEmpty,
    Near,
    Far,
}

impl SlotDepth {
    /// 该景深层级的槽位占位宽度（用于圆弧定位计算与点击命中区）。
    pub(super) fn slot_width(self) -> f32 {
        match self {
            Self::HeroEmpty => 340.0,
            Self::Near => 216.0,
            Self::Far => 144.0,
        }
    }

    fn image_size(self) -> (f32, f32) {
        match self {
            Self::HeroEmpty => (260.0, 346.0),
            Self::Near => (208.0, 294.0),
            Self::Far => (138.0, 196.0),
        }
    }

    fn base_opacity(self) -> f32 {
        match self {
            Self::HeroEmpty => 0.85,
            Self::Near => 0.76,
            Self::Far => 0.36,
        }
    }

    fn hover_opacity(self) -> f32 {
        match self {
            Self::HeroEmpty => 1.0,
            Self::Near => 0.98,
            Self::Far => 0.72,
        }
    }

    /// 沿半圆弧舞台后退时的非线性能量抬升（遵循 `1 - cos θ` 曲线：近景微抬紧贴弧线前缘，远景明显绕后上弯）。
    fn horizon_lift(self) -> f32 {
        match self {
            Self::HeroEmpty => 0.0,
            Self::Near => 10.0,
            Self::Far => 44.0,
        }
    }
}

/// 渲染侧边配角槽位（复用磁盘 WebP 离线 3D 快照，常态隐去名称，悬停柔和浮现）。
pub(super) fn render_side_skin_slot(
    skin: &SavedSkin,
    depth: SlotDepth,
    preview_paths: &HashMap<String, PathBuf>,
    cx: &mut Context<WardrobePage>,
) -> AnyElement {
    let tokens = SilexTheme::tokens(cx);
    let skin_id = skin.id;
    let elem_key = skin_id.as_u128() as u64;
    let slot_group = SharedString::from(format!("wardrobe-slot-{elem_key}"));
    let cache_key = skin.preview_cache_key();
    let preview_path = preview_paths.get(&cache_key).cloned();
    let display_name = skin.name.clone();
    let (img_w, img_h) = depth.image_size();
    let hover_op = depth.hover_opacity();
    let lift = depth.horizon_lift();

    div()
        .id(("wardrobe-stage-slot", elem_key))
        .group(slot_group.clone())
        .w(px(depth.slot_width()))
        .flex_shrink_0()
        .mb(px(lift))
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap(px(4.0))
        .cursor_pointer()
        .opacity(depth.base_opacity())
        .hover(move |s| s.opacity(hover_op).mb(px(lift + 6.0)))
        .active(move |s| s.mb(px((lift - 2.0).max(0.0))))
        .on_click(cx.listener(move |this, _, _, cx| {
            this.select_skin(skin_id, cx);
        }))
        .child(
            div()
                .w(px(img_w))
                .h(px(img_h))
                .flex()
                .items_center()
                .justify_center()
                .child(match preview_path {
                    Some(path) => img(path)
                        .w(px(img_w))
                        .h(px(img_h))
                        .object_fit(ObjectFit::Contain)
                        .into_any_element(),
                    None => div()
                        .flex()
                        .flex_col()
                        .items_center()
                        .gap(px(4.0))
                        .child(
                            Icon::new(IconName::Sparkles)
                                .size(px(16.0))
                                .text_color(tokens.text_muted),
                        )
                        .into_any_element(),
                }),
        )
        // 常态完全隐去名称保持展厅纯粹感，鼠标悬停时浮现极简磨砂名称胶囊
        .child(
            div()
                .h(px(22.0))
                .flex()
                .items_center()
                .justify_center()
                .opacity(0.0)
                .group_hover(slot_group, |s| s.opacity(1.0))
                .child(
                    div()
                        .max_w(px(depth.slot_width() - 8.0))
                        .px(px(10.0))
                        .py(px(2.0))
                        .rounded(LayoutTokens::radius_pill())
                        .bg(tokens.surface_card.opacity(0.84))
                        .border_1()
                        .border_color(tokens.border_subtle)
                        .truncate()
                        .text_size(if depth == SlotDepth::Near {
                            px(11.5)
                        } else {
                            px(10.5)
                        })
                        .text_color(tokens.text_primary)
                        .child(display_name),
                ),
        )
        .into_any_element()
}

/// 渲染基岩版风格的 `[+]` Minecraft 人形剪影导入槽位。
pub(super) fn render_add_silhouette_slot(
    depth: SlotDepth,
    slot_id: &'static str,
    cx: &mut Context<WardrobePage>,
) -> AnyElement {
    let tokens = SilexTheme::tokens(cx);
    let slot_group = SharedString::new_static(slot_id);
    let scale = match depth {
        SlotDepth::HeroEmpty => 1.0_f32,
        SlotDepth::Near => 0.72_f32,
        SlotDepth::Far => 0.48_f32,
    };
    let base_op = match depth {
        SlotDepth::HeroEmpty => 0.82,
        SlotDepth::Near => 0.48,
        SlotDepth::Far => 0.24,
    };
    let hover_op = match depth {
        SlotDepth::HeroEmpty => 1.0,
        SlotDepth::Near => 0.90,
        SlotDepth::Far => 0.62,
    };
    let lift = depth.horizon_lift();

    // 标准 MC 角色像素比例（单位像素 * scale）
    let head = 56.0 * scale;
    let eye_w = 10.0 * scale;
    let eye_h = 6.0 * scale;
    let torso_w = 56.0 * scale;
    let torso_h = 84.0 * scale;
    let arm_w = 24.0 * scale;
    let arm_h = 82.0 * scale;
    let leg_w = 27.0 * scale;
    let leg_h = 82.0 * scale;
    let seam = (2.0 * scale).max(1.0);

    let body_fill = tokens.text_muted.opacity(0.24);
    let limb_fill = tokens.text_muted.opacity(0.18);
    let eye_fill = tokens.bg_base.opacity(0.85);
    let border_col = tokens.border_strong.opacity(0.38);

    div()
        .id(slot_id)
        .group(slot_group.clone())
        .w(px(depth.slot_width()))
        .flex_shrink_0()
        .mb(px(lift))
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap(px(if depth == SlotDepth::HeroEmpty {
            14.0
        } else {
            6.0
        }))
        .cursor_pointer()
        .opacity(base_op)
        .hover(move |s| s.opacity(hover_op).mb(px(lift + 6.0)))
        .active(move |s| s.mb(px((lift - 2.0).max(0.0))))
        .on_click(cx.listener(|this, _, _, cx| {
            this.open_import_picker(cx);
        }))
        .child(
            // 人形剪影主体（头 + 躯干双臂 + 双腿）
            div()
                .flex()
                .flex_col()
                .items_center()
                .gap(px(seam))
                // 头部（带极简像素双眼）
                .child(
                    div()
                        .w(px(head))
                        .h(px(head))
                        .rounded(px(4.0 * scale))
                        .bg(body_fill)
                        .border_1()
                        .border_color(border_col)
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_center()
                        .gap(px(14.0 * scale))
                        .pt(px(6.0 * scale))
                        .child(
                            div()
                                .w(px(eye_w))
                                .h(px(eye_h))
                                .rounded(px(1.5))
                                .bg(eye_fill),
                        )
                        .child(
                            div()
                                .w(px(eye_w))
                                .h(px(eye_h))
                                .rounded(px(1.5))
                                .bg(eye_fill),
                        ),
                )
                // 左臂 + 躯干([+]) + 右臂
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_start()
                        .gap(px(seam))
                        .child(
                            div()
                                .w(px(arm_w))
                                .h(px(arm_h))
                                .rounded(px(3.0 * scale))
                                .bg(limb_fill)
                                .border_1()
                                .border_color(border_col),
                        )
                        .child(
                            div()
                                .w(px(torso_w))
                                .h(px(torso_h))
                                .rounded(px(3.0 * scale))
                                .bg(body_fill)
                                .border_1()
                                .border_color(border_col)
                                .flex()
                                .items_center()
                                .justify_center()
                                .child(
                                    div()
                                        .px(px(6.0 * scale))
                                        .py(px(4.0 * scale))
                                        .rounded(LayoutTokens::radius_xs())
                                        .bg(tokens.bg_base.opacity(0.42))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .child(
                                            Icon::new(IconName::Plus)
                                                .size(px(18.0 * scale))
                                                .text_color(tokens.text_primary),
                                        ),
                                ),
                        )
                        .child(
                            div()
                                .w(px(arm_w))
                                .h(px(arm_h))
                                .rounded(px(3.0 * scale))
                                .bg(limb_fill)
                                .border_1()
                                .border_color(border_col),
                        ),
                )
                // 双腿
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_start()
                        .gap(px(seam))
                        .child(
                            div()
                                .w(px(leg_w))
                                .h(px(leg_h))
                                .rounded(px(3.0 * scale))
                                .bg(limb_fill)
                                .border_1()
                                .border_color(border_col),
                        )
                        .child(
                            div()
                                .w(px(leg_w))
                                .h(px(leg_h))
                                .rounded(px(3.0 * scale))
                                .bg(limb_fill)
                                .border_1()
                                .border_color(border_col),
                        ),
                ),
        )
        .child(if depth == SlotDepth::HeroEmpty {
            div()
                .text_size(px(13.0))
                .text_color(tokens.text_secondary)
                .child(t!("wardrobe.drop_hint").to_string())
                .into_any_element()
        } else {
            div()
                .h(px(22.0))
                .flex()
                .items_center()
                .justify_center()
                .opacity(0.0)
                .group_hover(slot_group, |s| s.opacity(1.0))
                .child(
                    div()
                        .px(px(10.0))
                        .py(px(2.0))
                        .rounded(LayoutTokens::radius_pill())
                        .bg(tokens.surface_card.opacity(0.84))
                        .border_1()
                        .border_color(tokens.border_subtle)
                        .text_size(if depth == SlotDepth::Near {
                            px(11.0)
                        } else {
                            px(10.0)
                        })
                        .text_color(tokens.text_secondary)
                        .child(t!("wardrobe.import_skin").to_string()),
                )
                .into_any_element()
        })
        .into_any_element()
}

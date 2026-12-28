//! 3D 皮肤衣柜舞台侧边角色槽位与 `[+]` 人形剪影组件。

use std::collections::HashMap;
use std::path::PathBuf;

use gpui_kit::assets::IconName;
use gpui_kit::component::Icon;
use gpui_kit::{
    AnyElement, Context, InteractiveElement, IntoElement, ObjectFit, ParentElement,
    StatefulInteractiveElement, Styled, StyledImage as _, div, img, px,
};
use rust_i18n::t;
use silex_core::skin::SavedSkin;

use crate::pages::wardrobe::WardrobePage;
use crate::ui::theme::{LayoutTokens, SilexTheme};

/// 槽位景深等级（`0` 空态大主角，`1` 近侧配角，`2` 远侧配角）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum SlotDepth {
    HeroEmpty,
    Near,
    Far,
}

impl SlotDepth {
    /// 该景深层级的槽位占位宽度（用于左右对称占位，保持 C 位始终居中）。
    pub(super) fn slot_width(self) -> f32 {
        match self {
            Self::HeroEmpty => 340.0,
            Self::Near => 164.0,
            Self::Far => 114.0,
        }
    }

    fn image_size(self) -> (f32, f32) {
        match self {
            Self::HeroEmpty => (260.0, 346.0),
            Self::Near => (154.0, 224.0),
            Self::Far => (108.0, 158.0),
        }
    }

    fn base_opacity(self) -> f32 {
        match self {
            Self::HeroEmpty => 0.85,
            Self::Near => 0.78,
            Self::Far => 0.38,
        }
    }

    fn hover_opacity(self) -> f32 {
        match self {
            Self::HeroEmpty => 1.0,
            Self::Near => 0.98,
            Self::Far => 0.72,
        }
    }

    fn top_offset(self) -> f32 {
        match self {
            Self::HeroEmpty => 0.0,
            Self::Near => 12.0,
            Self::Far => 24.0,
        }
    }
}

/// 渲染空白对称占位槽（超出首尾 `[+]` 剪影之后使用，确保 C 位始终绝对居中）。
pub(super) fn render_empty_spacer(depth: SlotDepth) -> AnyElement {
    div()
        .w(px(depth.slot_width()))
        .flex_shrink_0()
        .into_any_element()
}

/// 渲染侧边配角槽位（复用磁盘 WebP 离线 3D 快照，零实时渲染开销）。
pub(super) fn render_side_skin_slot(
    skin: &SavedSkin,
    depth: SlotDepth,
    preview_paths: &HashMap<String, PathBuf>,
    cx: &mut Context<WardrobePage>,
) -> AnyElement {
    let tokens = SilexTheme::tokens(cx);
    let skin_id = skin.id;
    let elem_key = skin_id.as_u128() as u64;
    let cache_key = skin.preview_cache_key();
    let preview_path = preview_paths.get(&cache_key).cloned();
    let display_name = skin.name.clone();
    let (img_w, img_h) = depth.image_size();
    let hover_op = depth.hover_opacity();

    div()
        .id(("wardrobe-stage-slot", elem_key))
        .w(px(depth.slot_width()))
        .flex_shrink_0()
        .mt(px(depth.top_offset()))
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap(px(6.0))
        .cursor_pointer()
        .opacity(depth.base_opacity())
        .hover(move |s| s.opacity(hover_op).mt(px(depth.top_offset() - 4.0)))
        .active(move |s| s.mt(px(depth.top_offset() + 2.0)))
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
        .child(
            div()
                .max_w(px(depth.slot_width() - 12.0))
                .truncate()
                .text_size(if depth == SlotDepth::Near {
                    px(11.5)
                } else {
                    px(10.0)
                })
                .text_color(tokens.text_muted)
                .child(display_name),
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
    let scale = match depth {
        SlotDepth::HeroEmpty => 1.0_f32,
        SlotDepth::Near => 0.68_f32,
        SlotDepth::Far => 0.48_f32,
    };
    let base_op = match depth {
        SlotDepth::HeroEmpty => 0.82,
        SlotDepth::Near => 0.56,
        SlotDepth::Far => 0.30,
    };
    let hover_op = match depth {
        SlotDepth::HeroEmpty => 1.0,
        SlotDepth::Near => 0.92,
        SlotDepth::Far => 0.68,
    };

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

    let body_fill = tokens.text_muted.opacity(0.28);
    let limb_fill = tokens.text_muted.opacity(0.22);
    let eye_fill = tokens.bg_base.opacity(0.85);
    let border_col = tokens.border_strong.opacity(0.45);

    div()
        .id(slot_id)
        .w(px(depth.slot_width()))
        .flex_shrink_0()
        .mt(px(depth.top_offset()))
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap(px(if depth == SlotDepth::HeroEmpty {
            14.0
        } else {
            8.0
        }))
        .cursor_pointer()
        .opacity(base_op)
        .hover(move |s| s.opacity(hover_op).mt(px(depth.top_offset() - 4.0)))
        .active(move |s| s.mt(px(depth.top_offset() + 2.0)))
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
        .child(
            div()
                .text_size(match depth {
                    SlotDepth::HeroEmpty => px(13.0),
                    SlotDepth::Near => px(11.0),
                    SlotDepth::Far => px(10.0),
                })
                .text_color(tokens.text_secondary)
                .child(if depth == SlotDepth::HeroEmpty {
                    t!("wardrobe.drop_hint").to_string()
                } else {
                    t!("wardrobe.import_skin").to_string()
                }),
        )
        .into_any_element()
}

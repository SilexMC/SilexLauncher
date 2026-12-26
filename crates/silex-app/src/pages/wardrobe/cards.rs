//! 3D 皮肤衣柜右侧皮肤卡片与拖放导入提示视图组件。

use std::collections::HashMap;
use std::path::PathBuf;

use gpui_kit::assets::IconName;
use gpui_kit::component::Icon;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, FontWeight, InteractiveElement, IntoElement, ObjectFit, ParentElement,
    StatefulInteractiveElement, Styled, StyledImage as _, div, img, px,
};
use rust_i18n::t;
use silex_core::skin::{SavedSkin, SkinModelVariant};

use crate::pages::wardrobe::WardrobePage;
use crate::theme::{LayoutTokens, SilexTheme};

/// 渲染皮肤库单张卡片（展示磁盘 WebP 离线 3D 静态预览缩略图）。
pub(super) fn render_skin_card(
    skin: &SavedSkin,
    selected: bool,
    preview_paths: &HashMap<String, PathBuf>,
    cx: &mut Context<WardrobePage>,
) -> AnyElement {
    let tokens = SilexTheme::tokens(cx);
    let skin_id = skin.id;
    let elem_key = skin_id.as_u128() as u64;
    let cache_key = skin.preview_cache_key();
    let preview_path = preview_paths.get(&cache_key).cloned();
    let display_name = skin.name.clone();
    let variant_label = match skin.variant {
        SkinModelVariant::Classic => t!("wardrobe.variant_classic_short").to_string(),
        SkinModelVariant::Slim => t!("wardrobe.variant_slim_short").to_string(),
    };

    div()
        .id(("wardrobe-skin-card", elem_key))
        .w(px(156.0))
        .p(px(10.0))
        .rounded(LayoutTokens::radius_card())
        .bg(if selected {
            tokens.accent_soft
        } else {
            tokens.surface_card
        })
        .border_1()
        .border_color(if selected {
            tokens.accent
        } else {
            tokens.border_subtle
        })
        .cursor_pointer()
        .hover(|s| s.border_color(tokens.accent))
        .flex()
        .flex_col()
        .gap(px(8.0))
        .on_click(cx.listener(move |this, _, _, cx| {
            this.select_skin(skin_id, cx);
        }))
        .child(
            // 3D 静态 WebP 预览图容器 + 右上角状态/删除操作
            div()
                .relative()
                .w_full()
                .h(px(152.0))
                .rounded(LayoutTokens::radius_sm())
                .bg(tokens.surface_input)
                .border_1()
                .border_color(tokens.border_subtle)
                .flex()
                .items_center()
                .justify_center()
                .overflow_hidden()
                .map(|container| match preview_path {
                    Some(path) => container.child(
                        img(path)
                            .w(px(120.0))
                            .h(px(148.0))
                            .object_fit(ObjectFit::Contain),
                    ),
                    None => container.child(
                        div()
                            .flex()
                            .flex_col()
                            .items_center()
                            .gap(px(4.0))
                            .child(
                                Icon::new(IconName::Sparkles)
                                    .size(px(18.0))
                                    .text_color(tokens.text_muted),
                            )
                            .child(
                                div()
                                    .text_size(px(10.5))
                                    .text_color(tokens.text_muted)
                                    .child(t!("wardrobe.rendering_thumb").to_string()),
                            ),
                    ),
                })
                .when(selected, |container| {
                    container.child(
                        div()
                            .absolute()
                            .top(px(6.0))
                            .left(px(6.0))
                            .w(px(20.0))
                            .h(px(20.0))
                            .rounded(LayoutTokens::radius_pill())
                            .bg(tokens.accent)
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(
                                Icon::new(IconName::Check)
                                    .size(px(12.0))
                                    .text_color(tokens.bg_window),
                            ),
                    )
                })
                .child(
                    div()
                        .id(("wardrobe-skin-delete", elem_key))
                        .absolute()
                        .top(px(6.0))
                        .right(px(6.0))
                        .w(px(22.0))
                        .h(px(22.0))
                        .rounded(LayoutTokens::radius_xs())
                        .bg(tokens.surface_card)
                        .border_1()
                        .border_color(tokens.border_subtle)
                        .flex()
                        .items_center()
                        .justify_center()
                        .cursor_pointer()
                        .hover(|s| {
                            s.border_color(tokens.status_danger)
                                .bg(tokens.status_danger_bg)
                        })
                        .on_click(cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            this.delete_skin(skin_id, cx);
                        }))
                        .child(
                            Icon::new(IconName::Trash)
                                .size(px(12.0))
                                .text_color(tokens.status_danger),
                        ),
                ),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(4.0))
                .child(
                    div()
                        .w_full()
                        .truncate()
                        .text_size(px(13.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(tokens.text_strong)
                        .child(display_name),
                )
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap(px(4.0))
                        .child(
                            div()
                                .px(px(6.0))
                                .py(px(1.5))
                                .rounded(LayoutTokens::radius_pill())
                                .bg(tokens.surface_input)
                                .text_size(px(10.5))
                                .text_color(tokens.text_secondary)
                                .child(variant_label),
                    ),
                ),
        )
        .into_any_element()
}

/// 渲染底部拖放导入 PNG 提示区。
pub(super) fn render_drop_hint_banner(cx: &mut Context<WardrobePage>) -> impl IntoElement {
    let tokens = SilexTheme::tokens(cx);

    div()
        .w_full()
        .px(px(14.0))
        .py(px(10.0))
        .rounded(LayoutTokens::radius_card())
        .bg(tokens.surface_input)
        .border_1()
        .border_color(tokens.border_subtle)
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .gap(px(10.0))
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(8.0))
                .child(
                    Icon::new(IconName::Upload)
                        .size(px(15.0))
                        .text_color(tokens.accent),
                )
                .child(
                    div()
                        .text_size(px(12.0))
                        .text_color(tokens.text_secondary)
                        .child(t!("wardrobe.drop_hint").to_string()),
                ),
        )
        .child(
            div()
                .text_size(px(11.0))
                .text_color(tokens.text_muted)
                .child(t!("wardrobe.supported_formats").to_string()),
        )
}

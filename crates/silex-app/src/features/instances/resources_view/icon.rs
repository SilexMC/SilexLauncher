//! 实例资源与全局资源库行共用的类别图标、双语标签与 40x40 图标盒组件。

use gpui_kit::assets::IconName;
use gpui_kit::component::Icon;
use gpui_kit::{IntoElement, ObjectFit, ParentElement, Styled, StyledImage as _, div, img, px};
use rust_i18n::t;
use silex_content::store::ResourceKind;

use crate::ui::icon_cache::CachedIcon;
use crate::ui::theme::{LayoutTokens, ThemeTokens};

/// 根据资源类别返回对应的回退图标。
pub(super) fn kind_icon(kind: ResourceKind) -> IconName {
    match kind {
        ResourceKind::Mod => IconName::Puzzle,
        ResourceKind::ResourcePack => IconName::Palette,
        ResourceKind::ShaderPack => IconName::Sparkles,
        _ => IconName::Box,
    }
}

/// 根据资源类别返回双语短标签。
pub(super) fn kind_label(kind: ResourceKind) -> String {
    match kind {
        ResourceKind::Mod => t!("versions.filter_mods").to_string(),
        ResourceKind::ResourcePack => t!("versions.filter_resourcepacks").to_string(),
        ResourceKind::ShaderPack => t!("versions.filter_shaders").to_string(),
        _ => t!("versions.filter_all").to_string(),
    }
}

/// 渲染资源行左侧 40x40 图标容器（优先归档内嵌图，否则回退类别图标）。
pub(super) fn render_resource_icon(
    icon: Option<CachedIcon>,
    kind: ResourceKind,
    enabled: bool,
    tokens: ThemeTokens,
) -> impl IntoElement {
    let icon_box = div()
        .size(px(40.0))
        .flex_shrink_0()
        .rounded(LayoutTokens::radius_sm())
        .bg(tokens.surface_item)
        .border_1()
        .border_color(tokens.border_subtle)
        .overflow_hidden()
        .flex()
        .items_center()
        .justify_center();

    if let Some(cached) = icon {
        let mut inner = div()
            .size_full()
            .overflow_hidden()
            .rounded(LayoutTokens::radius_sm());
        if cached.light_backdrop {
            inner = inner.bg(gpui_kit::rgb(0xFFFFFF));
        }
        icon_box.child(
            inner.child(
                img(cached.image)
                    .size_full()
                    .rounded(LayoutTokens::radius_sm())
                    .object_fit(ObjectFit::Cover),
            ),
        )
    } else {
        icon_box.child(
            Icon::new(kind_icon(kind))
                .size(px(18.0))
                .text_color(if enabled {
                    tokens.accent
                } else {
                    tokens.text_muted
                }),
        )
    }
}

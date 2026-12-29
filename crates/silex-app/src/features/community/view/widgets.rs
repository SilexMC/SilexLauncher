//! Modrinth 社区视图共享卡片容器与项目图标渲染组件。

use gpui_kit::assets::IconName;
use gpui_kit::component::Icon;
use gpui_kit::{
    Div, InteractiveElement, IntoElement, ObjectFit, ParentElement, Pixels, SharedString, Styled,
    StyledImage as _, div, img,
};

use crate::features::community::core::icons::CachedIcon;
use crate::ui::theme::{LayoutTokens, ThemeTokens};

/// 渲染社区项目图标所需的样式与数据源参数。
pub(super) struct ProjectIconProps {
    pub(super) img_id: SharedString,
    pub(super) icon: Option<CachedIcon>,
    pub(super) fallback_icon: IconName,
    pub(super) size: Pixels,
    pub(super) radius: Pixels,
    pub(super) fallback_icon_size: Pixels,
    pub(super) placeholder_border: bool,
}

/// 标准社区页面卡片外壳容器。
pub(super) fn card_shell(tokens: ThemeTokens) -> Div {
    div()
        .w_full()
        .rounded(LayoutTokens::radius_card())
        .bg(tokens.surface_card)
        .border_1()
        .border_color(tokens.border_card)
        .shadow(tokens.shadow_card())
}

/// 渲染社区项目图标（已解码图片自动处理浅色底衬托，并绑定稳定 ID 以启用 GPUI 动图帧动画）。
pub(super) fn render_project_icon(
    props: ProjectIconProps,
    tokens: ThemeTokens,
) -> impl IntoElement + use<> {
    let ProjectIconProps {
        img_id,
        icon,
        fallback_icon,
        size,
        radius,
        fallback_icon_size,
        placeholder_border,
    } = props;
    let base = div()
        .size(size)
        .flex_shrink_0()
        .rounded(radius)
        .overflow_hidden()
        .flex()
        .items_center()
        .justify_center();

    if let Some(cached) = icon {
        let mut inner = div().size_full().overflow_hidden().rounded(radius);
        if cached.light_backdrop {
            inner = inner.bg(gpui_kit::rgb(0xFFFFFF));
        }
        base.bg(tokens.surface_item)
            .border_1()
            .border_color(tokens.border_subtle)
            .child(
                inner.child(
                    img(cached.image)
                        .id(img_id)
                        .size_full()
                        .rounded(radius)
                        .object_fit(ObjectFit::Cover),
                ),
            )
    } else {
        let mut placeholder = base.bg(tokens.accent_soft);
        if placeholder_border {
            placeholder = placeholder
                .border_1()
                .border_color(tokens.accent.opacity(0.35));
        }
        placeholder.child(
            Icon::new(fallback_icon)
                .size(fallback_icon_size)
                .text_color(tokens.accent),
        )
    }
}

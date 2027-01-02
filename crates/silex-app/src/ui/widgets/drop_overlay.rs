//! 统一外部文件拖放视觉覆盖层（燧石极简风格）。
//!
//! 配合父容器 `.group(group_name)`、`.relative()`、`.on_drag_move::<ExternalPaths>(|_, window, _| window.refresh())`
//! 与 `.on_drop::<ExternalPaths>(...)` 使用：
//! - GPUI 在 `FileDropEvent::Entered` / `Pending` 期间不会自动触发 `window.refresh()`，
//!   必须通过 `on_drag_move::<ExternalPaths>` 驱动窗口刷新，使 `cx.has_active_drag()` 与 `group_drag_over` 及时生效；
//! - 覆盖层仅在 `cx.has_active_drag()` 为真时挂载，平时不进入 DOM 树且零渲染开销，
//!   鼠标拖着外部文件悬停在对应热区时由 `group_drag_over::<ExternalPaths>` 自动切至可见态。

use gpui_kit::assets::IconName;
use gpui_kit::component::Icon;
use gpui_kit::{
    ExternalPaths, FontWeight, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, Styled as _, div, px,
};

use crate::ui::theme::{LayoutTokens, ThemeTokens};

/// 外部文件拖放悬停覆盖层组件。
pub(crate) struct DropOverlay {
    group: SharedString,
    icon: IconName,
    title: SharedString,
    subtitle: SharedString,
    tokens: ThemeTokens,
}

impl DropOverlay {
    /// 构造绑定至指定 `group` 热区的拖放覆盖层。
    pub(crate) fn new(
        group: impl Into<SharedString>,
        icon: IconName,
        title: impl Into<SharedString>,
        subtitle: impl Into<SharedString>,
        tokens: ThemeTokens,
    ) -> Self {
        Self {
            group: group.into(),
            icon,
            title: title.into(),
            subtitle: subtitle.into(),
            tokens,
        }
    }
}

impl IntoElement for DropOverlay {
    type Element = gpui_kit::Div;

    fn into_element(self) -> Self::Element {
        let tokens = self.tokens;

        div()
            .absolute()
            .inset_0()
            .p(px(16.0))
            .invisible()
            .flex()
            .items_center()
            .justify_center()
            .bg(tokens.surface_scrim.opacity(0.62))
            .rounded(LayoutTokens::radius_hero())
            .border_2()
            .border_color(tokens.accent)
            .group_drag_over::<ExternalPaths>(self.group, gpui_kit::Styled::visible)
            .child(
                div()
                    .max_w(px(360.0))
                    .px(px(28.0))
                    .py(px(24.0))
                    .rounded(LayoutTokens::radius_hero())
                    .bg(tokens.surface_modal)
                    .border_1()
                    .border_color(tokens.accent)
                    .shadow(tokens.shadow_window())
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(10.0))
                    .child(
                        div()
                            .size(px(48.0))
                            .rounded(LayoutTokens::radius_card())
                            .bg(tokens.accent_soft)
                            .border_1()
                            .border_color(tokens.accent)
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(
                                Icon::new(self.icon)
                                    .size(px(22.0))
                                    .text_color(tokens.accent),
                            ),
                    )
                    .child(
                        div()
                            .text_size(px(15.0))
                            .font_weight(FontWeight::BOLD)
                            .text_color(tokens.text_strong)
                            .text_center()
                            .child(self.title),
                    )
                    .child(
                        div()
                            .text_size(px(12.5))
                            .text_color(tokens.text_secondary)
                            .text_center()
                            .child(self.subtitle),
                    ),
            )
    }
}

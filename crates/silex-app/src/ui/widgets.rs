//! 零业务耦合的可复用 UI 积木库。
//!
//! 严格对照冻结原型 `DesignPrototype/src/components/` 与 `docs/reference/specs/ui-design.md` 实现，
//! 仅消费 `ui::theme::SilexTheme` 与 `gpui_kit`，严禁在此层直接调用 `silex-core` 或状态实体。

pub(crate) mod card;
pub(crate) mod drop_overlay;
pub(crate) mod modal;
pub(crate) mod motion;
pub(crate) mod pixel_art;
pub(crate) mod progress;
pub(crate) mod sidebar_nav;
pub(crate) mod status;

pub(crate) use card::SectionCard;
pub(crate) use drop_overlay::DropOverlay;
pub(crate) use modal::ModalDialog;
pub(crate) use pixel_art::{PixelAvatar, PixelBlock, PixelBlockKind};
pub(crate) use progress::{MemoryBar, MemorySegments, ProgressBar, ProgressTone};
pub(crate) use sidebar_nav::{SidebarNav, SidebarNavGroup, SidebarNavItem};
pub(crate) use status::{EmptyState, InlineHint, StatusBadge, Tone};

/// 内凹感无边框输入框外壳（供表单与设置卡片复用，调用方可按需附加 `.w_full()`）。
pub(crate) fn recessed_input(
    state: &gpui_kit::Entity<gpui_kit::component::input::InputState>,
    height: f32,
    tokens: crate::ui::theme::ThemeTokens,
) -> gpui_kit::Div {
    use gpui_kit::component::input::Input;
    use gpui_kit::{ParentElement as _, Styled as _, div, px};

    div()
        .h(px(height))
        .px(px(10.0))
        .rounded(crate::ui::theme::LayoutTokens::radius_sm())
        .bg(tokens.surface_input)
        .border_1()
        .border_color(tokens.border_card)
        .flex()
        .items_center()
        .child(
            div().flex_1().min_w_0().child(
                Input::new(state)
                    .appearance(false)
                    .bordered(false)
                    .focus_bordered(false),
            ),
        )
}

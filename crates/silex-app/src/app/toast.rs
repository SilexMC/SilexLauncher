//! 轻量级 Toast 通知数据结构、显示时长契约与通用悬浮渲染原语。

use std::time::Duration;

use gpui_kit::assets::IconName;
use gpui_kit::component::Icon;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, FontWeight, InteractiveElement, IntoElement, ParentElement, StatefulInteractiveElement,
    Styled, Window, div, px,
};

use crate::state::AppState;
use crate::ui::theme::{LayoutTokens, SilexTheme};
use crate::ui::widgets::motion::mount_entrance;

/// 轻量级 Toast 提示严重级别。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[allow(dead_code)]
pub(crate) enum ToastKind {
    /// 常规信息。
    Info,
    /// 成功反馈。
    Success,
    /// 警告提示。
    Warning,
    /// 错误提示。
    Error,
}

impl ToastKind {
    /// 返回对应严重级别的默认自动消失时长。
    pub(crate) fn default_ttl(self) -> Duration {
        match self {
            Self::Error => Duration::from_secs(5),
            Self::Info | Self::Success | Self::Warning => Duration::from_millis(3500),
        }
    }
}

/// 单条界面 Toast 通知。
#[derive(Debug, Clone, PartialEq, Eq)]
#[allow(dead_code)]
pub(crate) struct ToastItem {
    /// 递增唯一标识。
    pub(crate) id: u64,
    /// 提示级别。
    pub(crate) kind: ToastKind,
    /// 本地化展示文案。
    pub(crate) message: String,
}

/// 渲染右下角全局 Toast 通知栈（点击可手动关闭）。
pub(crate) fn render_toast_stack(window: &mut Window, cx: &mut App) -> impl IntoElement {
    let toasts: Vec<ToastItem> = cx.global::<AppState>().toasts.clone();
    let tokens = SilexTheme::tokens(cx);

    div()
        .absolute()
        .right(px(18.0))
        .bottom(px(18.0))
        .flex()
        .flex_col()
        .gap(px(8.0))
        .when(!toasts.is_empty(), |stack| {
            stack.children(toasts.into_iter().map(|toast| {
                let border_color = match toast.kind {
                    ToastKind::Info => tokens.border_strong,
                    ToastKind::Success => tokens.status_success,
                    ToastKind::Warning => tokens.status_warning,
                    ToastKind::Error => tokens.status_danger,
                };
                let icon_color = match toast.kind {
                    ToastKind::Info => tokens.status_info,
                    ToastKind::Success => tokens.status_success,
                    ToastKind::Warning => tokens.status_warning,
                    ToastKind::Error => tokens.status_danger,
                };
                let icon = match toast.kind {
                    ToastKind::Info => IconName::Info,
                    ToastKind::Success => IconName::CircleCheck,
                    ToastKind::Warning => IconName::TriangleAlert,
                    ToastKind::Error => IconName::CircleAlert,
                };
                let toast_id = toast.id;
                let (opacity, offset_x) =
                    mount_entrance(("toast-enter", toast_id), 24.0, 220, window, cx);

                div()
                    .id(("toast", toast_id))
                    .max_w(px(340.0))
                    .px(px(14.0))
                    .py(px(9.0))
                    .opacity(opacity)
                    .mr(-offset_x)
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(8.0))
                    .rounded(LayoutTokens::radius_sm())
                    .bg(tokens.surface_modal)
                    .border_1()
                    .border_color(border_color)
                    .shadow(tokens.shadow_popover())
                    .cursor_pointer()
                    .on_click(move |_, _, cx| {
                        AppState::dismiss_toast(cx, toast_id);
                    })
                    .child(Icon::new(icon).size(px(14.0)).text_color(icon_color))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_size(px(12.5))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(tokens.text_strong)
                            .child(toast.message),
                    )
            }))
        })
}

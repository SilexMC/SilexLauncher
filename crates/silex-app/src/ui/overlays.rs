//! 全局悬浮浮层：Toast 通知栈与左下角活跃下载指示器。

use gpui_kit::assets::IconName;
use gpui_kit::component::Icon;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, FontWeight, InteractiveElement, IntoElement, ParentElement, StatefulInteractiveElement,
    Styled, Window, div, px,
};
use rust_i18n::t;

use crate::components::motion::mount_entrance;
use crate::components::{ProgressBar, ProgressTone};
use crate::state::app::ToastItem;
use crate::state::downloads::DownloadCategory;
use crate::state::{AppState, NavRoute, ToastKind};
use crate::theme::{LayoutTokens, SilexTheme};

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

/// 渲染左下角全局下载活动指示器（仅在存在进行中的下载任务时显示，点击直达任务队列）。
pub(crate) fn render_download_activity_indicator(
    window: &mut Window,
    cx: &mut App,
) -> impl IntoElement {
    let tokens = SilexTheme::tokens(cx);
    let downloads = cx.global::<AppState>().downloads.read(cx);
    let active = downloads
        .active_running_task()
        .map(|task| (task.version.clone(), task.progress_ratio()));

    div()
        .absolute()
        .left(px(18.0))
        .bottom(px(18.0))
        .when_some(active, |wrap, (version, ratio)| {
            let pct = (ratio * 100.0).round() as u32;
            let (opacity, offset_y) =
                mount_entrance("global-dl-indicator-enter", 14.0, 220, window, cx);
            wrap.child(
                div()
                    .id("global-download-indicator")
                    .w(px(220.0))
                    .px(px(12.0))
                    .py(px(9.0))
                    .opacity(opacity)
                    .mb(-offset_y)
                    .flex()
                    .flex_col()
                    .gap(px(6.0))
                    .rounded(LayoutTokens::radius_card())
                    .bg(tokens.surface_modal)
                    .border_1()
                    .border_color(tokens.border_strong)
                    .shadow(tokens.shadow_popover())
                    .cursor_pointer()
                    .hover(move |s| s.border_color(tokens.accent))
                    .on_click(|_, _, cx| {
                        let downloads = cx.global::<AppState>().downloads.clone();
                        downloads.update(cx, |state, cx| {
                            state.set_category(DownloadCategory::Tasks, cx);
                        });
                        AppState::set_route(cx, NavRoute::Downloads);
                    })
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .gap(px(8.0))
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(6.0))
                                    .child(
                                        Icon::new(IconName::Download)
                                            .size(px(13.0))
                                            .text_color(tokens.accent),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(12.0))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(tokens.text_strong)
                                            .child(format!(
                                                "{} {}",
                                                t!("downloads.downloading_short"),
                                                version
                                            )),
                                    ),
                            )
                            .child(
                                div()
                                    .text_size(px(11.5))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(tokens.accent)
                                    .child(format!("{pct}%")),
                            ),
                    )
                    .child(
                        ProgressBar::new(ratio)
                            .id("global-dl-progress")
                            .tone(ProgressTone::Accent)
                            .height(5.0),
                    ),
            )
        })
}

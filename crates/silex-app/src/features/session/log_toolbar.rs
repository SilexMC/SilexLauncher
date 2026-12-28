//! 独立日志窗口工具栏、异常退出提示条以及脱敏日志复制与导出动作。

use gpui_kit::assets::IconName;
use gpui_kit::component::Icon;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::Input;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, AsyncApp, ClipboardItem, Context, FontWeight, InteractiveElement, IntoElement,
    ParentElement, StatefulInteractiveElement, Styled, div, px,
};
use rust_i18n::t;
use silex_core::launch::GameLogLevel;

use super::LogStoreGlobal;
use super::launch::cancel_or_kill_launch;
use super::log_window::LogWindow;
use super::logs_store::export_sanitized_logs_to_path;
use crate::features::instances::core::LaunchPhase;
use crate::state::{AppState, ToastKind};
use crate::ui::theme::{LayoutTokens, SilexTheme, ThemeTokens};

/// 渲染日志窗口顶部过滤与操作工具栏（1:1 对齐冻结原型）。
pub(crate) fn render_log_toolbar(win: &LogWindow, cx: &mut Context<LogWindow>) -> impl IntoElement {
    let tokens = SilexTheme::tokens(cx);
    let (active_level, is_running) = {
        let logs = LogStoreGlobal::entity(cx);
        let store = logs.read(cx);
        let phase = crate::features::instances::InstanceStoreGlobal::entity(cx)
            .read(cx)
            .launch_phase;
        (
            store.filter.level,
            store.is_process_running() || phase == LaunchPhase::Running,
        )
    };

    div()
        .w_full()
        .flex_shrink_0()
        .px(px(12.0))
        .py(px(8.0))
        .bg(tokens.bg_canvas)
        .border_b_1()
        .border_color(tokens.border_subtle)
        .flex()
        .flex_row()
        .items_center()
        .gap(px(8.0))
        .child(render_level_filters(active_level, tokens))
        .child(
            div()
                .flex_1()
                .min_w(px(140.0))
                .child(Input::new(&win.search_input)),
        )
        .child(render_toolbar_actions(is_running, tokens))
}

fn render_level_filters(
    active_level: Option<GameLogLevel>,
    tokens: ThemeTokens,
) -> impl IntoElement {
    let levels = [
        ("log-lvl-all", None, "ALL"),
        ("log-lvl-info", Some(GameLogLevel::Info), "INFO"),
        ("log-lvl-warn", Some(GameLogLevel::Warn), "WARN"),
        ("log-lvl-error", Some(GameLogLevel::Error), "ERROR"),
    ];

    div()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(6.0))
        .children(levels.into_iter().map(|(id, lvl, label)| {
            let active = active_level == lvl;
            div()
                .id(id)
                .h(px(30.0))
                .px(px(12.0))
                .rounded(LayoutTokens::radius_sm())
                .bg(if active {
                    tokens.accent
                } else {
                    tokens.surface_item
                })
                .border_1()
                .border_color(if active {
                    tokens.accent
                } else {
                    tokens.border_card
                })
                .flex()
                .items_center()
                .text_size(px(12.0))
                .font_weight(FontWeight::BOLD)
                .text_color(if active {
                    tokens.accent_fg
                } else {
                    tokens.text_primary
                })
                .cursor_pointer()
                .hover(move |s| {
                    s.bg(if active {
                        tokens.accent_hover
                    } else {
                        tokens.surface_item_hover
                    })
                })
                .on_click(move |_, _, cx| {
                    let logs = LogStoreGlobal::entity(cx);
                    logs.update(cx, |s, cx| s.set_level_filter(lvl, cx));
                })
                .child(label)
        }))
}

fn render_toolbar_actions(is_running: bool, tokens: ThemeTokens) -> impl IntoElement {
    div()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(6.0))
        .child(
            div()
                .id("log-copy-btn")
                .size(px(30.0))
                .rounded(LayoutTokens::radius_sm())
                .bg(tokens.surface_item)
                .border_1()
                .border_color(tokens.border_card)
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .hover(move |s| s.bg(tokens.surface_item_hover))
                .on_click(|_, _, cx| copy_sanitized_logs(cx))
                .child(
                    Icon::new(IconName::Copy)
                        .size(px(14.0))
                        .text_color(tokens.text_secondary),
                ),
        )
        .child(
            div()
                .id("log-export-btn")
                .size(px(30.0))
                .rounded(LayoutTokens::radius_sm())
                .bg(tokens.surface_item)
                .border_1()
                .border_color(tokens.border_card)
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .hover(move |s| s.bg(tokens.surface_item_hover))
                .on_click(|_, _, cx| export_sanitized_logs(cx))
                .child(
                    Icon::new(IconName::Download)
                        .size(px(14.0))
                        .text_color(tokens.text_secondary),
                ),
        )
        .when(is_running, |row| {
            row.child(
                Button::new("log-kill-btn")
                    .danger()
                    .icon(IconName::Square)
                    .label(t!("logs.kill_game").to_string())
                    .on_click(|_, _, cx| cancel_or_kill_launch(cx)),
            )
        })
}

/// 渲染非零异常退出码提示条。
pub(crate) fn render_exit_banner(exit_code: i32, cx: &mut Context<LogWindow>) -> impl IntoElement {
    let tokens = SilexTheme::tokens(cx);

    div()
        .w_full()
        .flex_shrink_0()
        .px(px(14.0))
        .py(px(8.0))
        .bg(tokens.status_danger_bg)
        .border_b_1()
        .border_color(tokens.status_danger)
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .gap(px(10.0))
        .child(
            div()
                .text_size(px(12.5))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(tokens.status_danger)
                .child(format!("{}: {exit_code}", t!("logs.abnormal_exit"))),
        )
        .child(
            Button::new("log-banner-export")
                .icon(IconName::Download)
                .label(t!("logs.export").to_string())
                .on_click(|_, _, cx| export_sanitized_logs(cx)),
        )
}

/// 一键复制经 `LogSanitizer` 脱敏后的全部日志文本至系统剪贴板。
fn copy_sanitized_logs(cx: &mut App) {
    let text = LogStoreGlobal::entity(cx)
        .read(cx)
        .buffer
        .export_plain_text();
    cx.write_to_clipboard(ClipboardItem::new_string(text));
    AppState::push_toast(cx, ToastKind::Success, t!("logs.copied_toast").to_string());
}

/// 通过系统文件保存对话框选择路径并委托状态层异步导出脱敏日志。
fn export_sanitized_logs(cx: &mut App) {
    let default_dir = {
        let app = cx.global::<AppState>();
        app.paths
            .as_ref()
            .map(|p| p.data_dir.clone())
            .unwrap_or_else(|| app.config.minecraft_dir.clone())
    };

    let receiver = cx.prompt_for_new_path(&default_dir, Some("silex-sanitized.log"));
    cx.spawn(async move |cx: &mut AsyncApp| {
        if let Ok(Ok(Some(target_path))) = receiver.await {
            cx.update(|cx| export_sanitized_logs_to_path(cx, target_path));
        }
    })
    .detach();
}

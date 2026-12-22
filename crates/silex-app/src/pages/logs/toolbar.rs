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

use crate::pages::logs::LogWindow;
use crate::state::launch::cancel_or_kill_launch;
use crate::state::logs::export_sanitized_logs_to_path;
use crate::state::{AppState, LaunchPhase, ToastKind};
use crate::theme::{LayoutTokens, SilexTheme, ThemeTokens};

/// 渲染日志窗口顶部过滤与操作工具栏。
pub(crate) fn render_log_toolbar(win: &LogWindow, cx: &mut Context<LogWindow>) -> impl IntoElement {
    let tokens = SilexTheme::tokens(cx);
    let (active_level, auto_scroll, is_running) = {
        let app = cx.global::<AppState>();
        let store = app.logs.read(cx);
        let phase = app.versions.read(cx).launch_phase;
        (
            store.filter.level,
            store.filter.auto_scroll,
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
        .flex_wrap()
        .gap(px(8.0))
        .child(render_level_filters(active_level, tokens))
        .child(
            div().flex_1().min_w(px(140.0)).child(
                Input::new(&win.search_input).prefix(
                    Icon::new(IconName::Search)
                        .size(px(14.0))
                        .text_color(tokens.text_muted),
                ),
            ),
        )
        .child(render_toolbar_actions(auto_scroll, is_running, tokens))
}

fn render_level_filters(
    active_level: Option<GameLogLevel>,
    tokens: ThemeTokens,
) -> impl IntoElement {
    let levels = [
        ("log-lvl-all", None, t!("logs.level_all").to_string()),
        (
            "log-lvl-info",
            Some(GameLogLevel::Info),
            t!("logs.level_info").to_string(),
        ),
        (
            "log-lvl-warn",
            Some(GameLogLevel::Warn),
            t!("logs.level_warn").to_string(),
        ),
        (
            "log-lvl-error",
            Some(GameLogLevel::Error),
            t!("logs.level_error").to_string(),
        ),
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
                .h(px(28.0))
                .px(px(10.0))
                .rounded(LayoutTokens::radius_sm())
                .bg(if active {
                    tokens.accent_soft
                } else {
                    tokens.surface_card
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
                .font_weight(if active {
                    FontWeight::SEMIBOLD
                } else {
                    FontWeight::NORMAL
                })
                .text_color(if active {
                    tokens.accent
                } else {
                    tokens.text_primary
                })
                .cursor_pointer()
                .on_click(move |_, _, cx| {
                    let logs = cx.global::<AppState>().logs.clone();
                    logs.update(cx, |s, cx| s.set_level_filter(lvl, cx));
                })
                .child(label)
        }))
}

fn render_toolbar_actions(
    auto_scroll: bool,
    is_running: bool,
    tokens: ThemeTokens,
) -> impl IntoElement {
    div()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(8.0))
        .child(
            div()
                .id("log-auto-scroll")
                .h(px(28.0))
                .px(px(10.0))
                .rounded(LayoutTokens::radius_sm())
                .bg(if auto_scroll {
                    tokens.accent_soft
                } else {
                    tokens.surface_card
                })
                .border_1()
                .border_color(if auto_scroll {
                    tokens.accent
                } else {
                    tokens.border_card
                })
                .flex()
                .flex_row()
                .items_center()
                .gap(px(5.0))
                .text_size(px(12.0))
                .text_color(if auto_scroll {
                    tokens.accent
                } else {
                    tokens.text_secondary
                })
                .cursor_pointer()
                .on_click(move |_, _, cx| {
                    let logs = cx.global::<AppState>().logs.clone();
                    logs.update(cx, |s, cx| s.set_auto_scroll(!auto_scroll, cx));
                })
                .child(
                    Icon::new(IconName::ArrowDownToLine)
                        .size(px(13.0))
                        .text_color(if auto_scroll {
                            tokens.accent
                        } else {
                            tokens.text_secondary
                        }),
                )
                .child(t!("logs.auto_scroll").to_string()),
        )
        .child(
            Button::new("log-copy-btn")
                .icon(IconName::Copy)
                .label(t!("logs.copy").to_string())
                .on_click(|_, _, cx| copy_sanitized_logs(cx)),
        )
        .child(
            Button::new("log-export-btn")
                .icon(IconName::Download)
                .label(t!("logs.export").to_string())
                .on_click(|_, _, cx| export_sanitized_logs(cx)),
        )
        .child(
            Button::new("log-clear-btn")
                .icon(IconName::Trash)
                .label(t!("logs.clear").to_string())
                .on_click(|_, _, cx| {
                    let logs = cx.global::<AppState>().logs.clone();
                    logs.update(cx, |s, cx| s.clear(cx));
                }),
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
    let text = cx
        .global::<AppState>()
        .logs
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

//! 独立日志窗口工具栏、异常退出提示条以及脱敏日志复制与导出动作。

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
use crate::runtime::TokioRuntime;
use crate::state::launch::cancel_or_kill_launch;
use crate::state::{AppState, LaunchPhase, ToastKind};
use crate::theme::{LayoutTokens, SilexTheme};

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
        .child(
            div()
                .flex_1()
                .min_w(px(140.0))
                .child(Input::new(&win.search_input)),
        )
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
                .items_center()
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
                .child(t!("logs.auto_scroll").to_string()),
        )
        .child(
            Button::new("log-copy-btn")
                .label(t!("logs.copy").to_string())
                .on_click(|_, _, cx| copy_sanitized_logs(cx)),
        )
        .child(
            Button::new("log-export-btn")
                .label(t!("logs.export").to_string())
                .on_click(|_, _, cx| export_sanitized_logs(cx)),
        )
        .child(
            Button::new("log-clear-btn")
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

/// 通过系统文件保存对话框异步导出脱敏日志文件。
fn export_sanitized_logs(cx: &mut App) {
    let (content, default_dir) = {
        let app = cx.global::<AppState>();
        let text = app.logs.read(cx).buffer.export_plain_text();
        let dir = app
            .paths
            .as_ref()
            .map(|p| p.data_dir.clone())
            .unwrap_or_else(|| app.config.minecraft_dir.clone());
        (text, dir)
    };

    let receiver = cx.prompt_for_new_path(&default_dir, Some("silex-sanitized.log"));
    cx.spawn(async move |cx: &mut AsyncApp| {
        if let Ok(Ok(Some(target_path))) = receiver.await {
            let write_task = cx.update(|cx| {
                TokioRuntime::spawn(cx, async move {
                    tokio::task::spawn_blocking(move || std::fs::write(&target_path, content)).await
                })
            });
            if let Some(task) = write_task {
                let outcome = task.await;
                cx.update(|cx| match outcome {
                    Ok(Ok(Ok(()))) => {
                        AppState::push_toast(
                            cx,
                            ToastKind::Success,
                            t!("logs.exported_toast").to_string(),
                        );
                    }
                    Ok(Ok(Err(err))) => {
                        AppState::push_toast(
                            cx,
                            ToastKind::Error,
                            format!("{}: {err}", t!("logs.export_failed")),
                        );
                    }
                    _ => {}
                });
            }
        }
    })
    .detach();
}

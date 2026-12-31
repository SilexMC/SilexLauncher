//! 独立实时脱敏日志窗口（跨窗共享 `Entity<LogStore>` + 虚拟滚动）。
//!
//! 严格仅消费经 `silex-core::launch::LogSanitizer` 脱敏后的日志流，绝不接触原始未脱敏内容。

use super::{LogStoreGlobal, log_toolbar as toolbar};

use gpui_kit::assets::IconName;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::{ActiveTheme as _, Icon, TitleBar};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, AppContext, AsyncApp, Context, Entity, FontWeight, InteractiveElement, IntoElement,
    ParentElement, Render, ScrollStrategy, StatefulInteractiveElement, Styled, Subscription,
    UniformListScrollHandle, Window, WindowBounds, WindowControlArea, WindowOptions, div, px,
    uniform_list,
};
use rust_i18n::t;
use silex_core::launch::{GameLogLevel, LogStream};

use crate::app::AppState;
use crate::app::toast::render_toast_stack;
use crate::ui::theme::{LayoutTokens, SilexTheme};
use crate::ui::widgets::{EmptyState, StatusBadge, Tone};

const LOG_WINDOW_W: f32 = 880.0;
const LOG_WINDOW_H: f32 = 560.0;
const LOG_WINDOW_MIN_W: f32 = 640.0;
const LOG_WINDOW_MIN_H: f32 = 380.0;

/// 打开或聚焦独立实时脱敏日志窗口（全局单例句柄守卫）。
pub(crate) fn open_or_focus_log_window(cx: &mut App) {
    if let Some(handle) = cx.global::<AppState>().log_window {
        if handle
            .update(cx, |_, window, _| window.activate_window())
            .is_ok()
        {
            return;
        }
        AppState::set_log_window(cx, None);
    }

    let window_size = LayoutTokens::resolve_window_size_for_primary_display(
        (LOG_WINDOW_W, LOG_WINDOW_H),
        (LOG_WINDOW_MIN_W, LOG_WINDOW_MIN_H),
        cx,
    );
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::centered(None, window_size.initial, cx)),
        window_min_size: Some(window_size.min),
        titlebar: Some(TitleBar::title_bar_options()),
        ..WindowOptions::default()
    };

    let task = gpui_kit::open_window(options, cx, move |window, cx| {
        cx.new(|cx| LogWindow::new(window, cx))
    });

    cx.spawn(async move |cx: &mut AsyncApp| {
        if let Ok((handle, _entity)) = task.await {
            cx.update(|cx| {
                AppState::set_log_window(cx, Some(handle));
                cx.refresh_windows();
            });
        }
    })
    .detach();
}

/// 独立实时脱敏日志窗口根视图实体。
pub(crate) struct LogWindow {
    pub(crate) search_input: Entity<InputState>,
    scroll_handle: UniformListScrollHandle,
    last_line_count: usize,
    last_locale: crate::infra::i18n::AppLocale,
    _subscriptions: Vec<Subscription>,
}

impl LogWindow {
    /// 构造日志窗口实体并订阅全局共享 [`super::LogStore`]。
    pub(crate) fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let search_input =
            cx.new(|cx| InputState::new(window, cx).placeholder(t!("logs.search").to_string()));

        let logs = LogStoreGlobal::entity(cx);
        let versions = crate::features::instances::InstanceStoreGlobal::entity(cx);
        let log_sub = cx.observe(&logs, |_, _, cx| cx.notify());
        let ver_sub = cx.observe(&versions, |_, _, cx| cx.notify());
        let search_sub = cx.subscribe(&search_input, |_, input, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                let kw = input.read(cx).value().to_string();
                let logs = LogStoreGlobal::entity(cx);
                logs.update(cx, |store, cx| store.set_keyword(kw, cx));
            }
        });
        let release_sub = cx.on_release(|_, cx| {
            AppState::set_log_window(cx, None);
            cx.refresh_windows();
        });

        Self {
            search_input,
            scroll_handle: UniformListScrollHandle::new(),
            last_line_count: 0,
            last_locale: cx.global::<AppState>().locale,
            _subscriptions: vec![log_sub, ver_sub, search_sub, release_sub],
        }
    }

    fn render_titlebar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let tokens = SilexTheme::tokens(cx);
        let running_pid = LogStoreGlobal::entity(cx).read(cx).running_pid;

        div()
            .h(px(42.0))
            .w_full()
            .flex_shrink_0()
            .px(px(14.0))
            .bg(tokens.bg_header)
            .border_b_1()
            .border_color(tokens.border_subtle)
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .gap(px(10.0))
            .child(
                div()
                    .flex_1()
                    .h_full()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(8.0))
                    .window_control_area(WindowControlArea::Drag)
                    .child(
                        Icon::new(IconName::Terminal)
                            .size(px(15.0))
                            .text_color(tokens.accent),
                    )
                    .child(
                        div()
                            .text_size(px(13.5))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(tokens.text_strong)
                            .child(t!("logs.title").to_string()),
                    )
                    .when_some(running_pid, |row, pid| {
                        row.child(
                            StatusBadge::new(format!("{} {pid}", t!("logs.running_pid")))
                                .tone(Tone::Success)
                                .with_dot(),
                        )
                    }),
            )
            .child(
                div().flex().flex_row().items_center().gap(px(4.0)).child(
                    div()
                        .id("log-win-close")
                        .w(px(28.0))
                        .h(px(26.0))
                        .rounded(LayoutTokens::radius_xs())
                        .flex()
                        .items_center()
                        .justify_center()
                        .cursor_pointer()
                        .hover(move |s| s.bg(tokens.status_danger_solid))
                        .on_click(|_, window, _| window.remove_window())
                        .child(
                            Icon::new(IconName::Close)
                                .size(px(13.0))
                                .text_color(tokens.text_secondary),
                        ),
                ),
            )
    }

    fn render_log_stream(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let tokens = SilexTheme::tokens(cx);
        let (filtered_count, auto_scroll) = {
            let logs = LogStoreGlobal::entity(cx);
            let store = logs.read(cx);
            let count = store.buffer.filtered(&store.filter).len();
            (count, store.filter.auto_scroll)
        };

        if auto_scroll && filtered_count > self.last_line_count && filtered_count > 0 {
            self.scroll_handle
                .scroll_to_item(filtered_count - 1, ScrollStrategy::Bottom);
        }
        self.last_line_count = filtered_count;

        if filtered_count == 0 {
            return div()
                .flex_1()
                .min_h_0()
                .w_full()
                .bg(tokens.surface_log_body)
                .flex()
                .items_center()
                .justify_center()
                .child(EmptyState::new(
                    IconName::Terminal,
                    t!("logs.empty").to_string(),
                ))
                .into_any_element();
        }

        uniform_list(
            "silex-log-virtual-list",
            filtered_count,
            cx.processor(move |_this, range: std::ops::Range<usize>, _window, cx| {
                let tokens = SilexTheme::tokens(cx);
                let mono = cx.theme().mono_font_family.clone();
                let logs = LogStoreGlobal::entity(cx);
                let store = logs.read(cx);
                let matched = store.buffer.filtered(&store.filter);

                range
                    .filter_map(|idx| matched.get(idx).copied())
                    .map(|entry| {
                        let (lvl_text, lvl_fg, lvl_bg) = match entry.level {
                            GameLogLevel::Info => {
                                ("INFO", tokens.status_info, tokens.status_info_bg)
                            }
                            GameLogLevel::Warn => {
                                ("WARN", tokens.status_warning, tokens.status_warning_bg)
                            }
                            GameLogLevel::Error => {
                                ("ERROR", tokens.status_danger, tokens.status_danger_bg)
                            }
                            GameLogLevel::Debug => {
                                ("DEBUG", tokens.text_muted, tokens.surface_item)
                            }
                            GameLogLevel::Unknown => {
                                ("LOG", tokens.text_secondary, tokens.surface_item)
                            }
                        };
                        let (src_text, src_color) = match entry.stream {
                            LogStream::Stdout => ("[stdout]", tokens.text_muted),
                            LogStream::Stderr => ("[stderr]", tokens.status_danger),
                        };
                        let msg = entry.message.clone();
                        let line_no = entry.id;

                        div()
                            .w_full()
                            .h(px(22.0))
                            .px(px(12.0))
                            .font_family(mono.clone())
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(8.0))
                            .text_size(px(12.0))
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .child(
                                div()
                                    .w(px(56.0))
                                    .flex_shrink_0()
                                    .text_color(tokens.text_muted)
                                    .child(format!("[#{line_no:>4}]")),
                            )
                            .child(
                                div()
                                    .w(px(52.0))
                                    .h(px(18.0))
                                    .flex_shrink_0()
                                    .px(px(5.0))
                                    .rounded(LayoutTokens::radius_xs())
                                    .bg(lvl_bg)
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .text_size(px(10.5))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(lvl_fg)
                                    .child(lvl_text),
                            )
                            .child(div().flex_shrink_0().text_color(src_color).child(src_text))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .overflow_hidden()
                                    .whitespace_nowrap()
                                    .truncate()
                                    .text_color(tokens.text_primary)
                                    .child(msg),
                            )
                    })
                    .collect::<Vec<_>>()
            }),
        )
        .flex_1()
        .min_h_0()
        .w_full()
        .bg(tokens.surface_log_body)
        .track_scroll(&self.scroll_handle)
        .into_any_element()
    }
}

impl Render for LogWindow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let locale = cx.global::<AppState>().locale;
        if self.last_locale != locale {
            self.last_locale = locale;
            let placeholder = t!("logs.search").to_string();
            self.search_input
                .update(cx, |s, cx| s.set_placeholder(placeholder, window, cx));
        }
        let tokens = SilexTheme::tokens(cx);
        let abnormal_exit = LogStoreGlobal::entity(cx)
            .read(cx)
            .last_exit_code
            .filter(|code| *code != 0);

        div()
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .bg(tokens.bg_window)
            .text_color(tokens.text_primary)
            .overflow_hidden()
            .child(self.render_titlebar(cx))
            .child(toolbar::render_log_toolbar(self, cx))
            .when_some(abnormal_exit, |root, code| {
                root.child(toolbar::render_exit_banner(code, cx))
            })
            .child(self.render_log_stream(cx))
            .child(render_toast_stack(window, cx))
    }
}

//! 设置页「启动」分区：可折叠启动选项与高级启动选项卡片。

use gpui_kit::assets::IconName;
use gpui_kit::component::Icon;
use gpui_kit::component::input::Input;
use gpui_kit::component::select::Select;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, Context, FontWeight, InteractiveElement, IntoElement, ParentElement, SharedString,
    StatefulInteractiveElement, Styled, Window, div, px,
};
use rust_i18n::t;

use crate::app::AppState;
use crate::features::settings::SettingsPage;
use crate::features::settings::performance::{
    CollapsibleCardSpec, collapsible_card, h_row, mono_span, text_span, v_col,
};
use crate::features::settings::store::update_and_persist_config;
use crate::ui::theme::{LayoutTokens, ThemeTokens};
use crate::ui::widgets::recessed_input;

/// 渲染可折叠「启动选项」卡片（窗口大小、启动器可见性、自定义信息）。
pub(super) fn render_launch_options_card(
    page: &SettingsPage,
    tokens: ThemeTokens,
    mono: SharedString,
    window: &mut Window,
    cx: &mut Context<SettingsPage>,
) -> impl IntoElement {
    let entity = cx.entity();
    collapsible_card(
        CollapsibleCardSpec {
            toggle_id: "set-launch-options-toggle",
            title: t!("settings.launch_options_title").to_string(),
            open: page.launch.cards.launch_options,
            max_body_h: 280.0,
            tokens,
        },
        window,
        cx,
        move |_, _, cx| {
            entity.update(cx, |this, cx| {
                this.launch.cards.launch_options = !this.launch.cards.launch_options;
                cx.notify();
            });
        },
        v_col(14.0)
            .px(px(18.0))
            .pb(px(18.0))
            .pt(px(14.0))
            .border_t_1()
            .border_color(tokens.border_subtle)
            .child(option_row(
                t!("settings.launch_window_size").to_string(),
                None,
                v_col(8.0)
                    .child(Select::new(&page.launch.window_size_select).w_full())
                    .when(page.launch.window_size_custom, |col| {
                        col.child(
                            h_row(8.0)
                                .child(recessed_unit_input(
                                    &page.launch.window_width_input,
                                    "px",
                                    mono.clone(),
                                    tokens,
                                ))
                                .child(text_span("×", 13.0, FontWeight::MEDIUM, tokens.text_muted))
                                .child(recessed_unit_input(
                                    &page.launch.window_height_input,
                                    "px",
                                    mono,
                                    tokens,
                                )),
                        )
                    }),
                tokens,
            ))
            .child(option_row(
                t!("settings.launch_visibility").to_string(),
                None,
                Select::new(&page.launch.launcher_visibility_select).w_full(),
                tokens,
            ))
            .child(option_row(
                t!("settings.launch_custom_info").to_string(),
                None,
                recessed_input(&page.launch.custom_info_input, 36.0, tokens).w_full(),
                tokens,
            )),
    )
}

/// 渲染可折叠「高级启动选项」卡片（JVM 参数、游戏参数、启动前命令及开关项）。
pub(super) fn render_advanced_launch_card(
    page: &SettingsPage,
    tokens: ThemeTokens,
    window: &mut Window,
    cx: &mut Context<SettingsPage>,
) -> impl IntoElement {
    let (high_perf_gpu, prefer_java_exe, lock_memory) = {
        let flags = cx.global::<AppState>().config.launch.runtime_flags;
        (
            flags.high_perf_gpu,
            flags.prefer_java_exe,
            flags.lock_memory,
        )
    };
    let entity = cx.entity();

    collapsible_card(
        CollapsibleCardSpec {
            toggle_id: "set-adv-launch-toggle",
            title: t!("settings.advanced_launch_title").to_string(),
            open: page.launch.cards.advanced_launch,
            max_body_h: 360.0,
            tokens,
        },
        window,
        cx,
        move |_, _, cx| {
            entity.update(cx, |this, cx| {
                this.launch.cards.advanced_launch = !this.launch.cards.advanced_launch;
                cx.notify();
            });
        },
        v_col(14.0)
            .px(px(18.0))
            .pb(px(18.0))
            .pt(px(14.0))
            .border_t_1()
            .border_color(tokens.border_subtle)
            .child(option_row(
                t!("settings.launch_jvm_args").to_string(),
                None,
                recessed_input(&page.launch.jvm_args_input, 36.0, tokens).w_full(),
                tokens,
            ))
            .child(option_row(
                t!("settings.launch_game_args").to_string(),
                None,
                recessed_input(&page.launch.game_args_input, 36.0, tokens).w_full(),
                tokens,
            ))
            .child(option_row(
                t!("settings.launch_pre_command").to_string(),
                None,
                recessed_input(&page.launch.pre_launch_cmd_input, 36.0, tokens).w_full(),
                tokens,
            ))
            .child(
                v_col(8.0)
                    .pt(px(4.0))
                    .border_t_1()
                    .border_color(tokens.border_subtle)
                    .child(checkbox_option_row(
                        "set-adv-gpu",
                        t!("settings.launch_high_perf_gpu").to_string(),
                        high_perf_gpu,
                        tokens,
                        |_, _, cx| {
                            update_and_persist_config(
                                cx,
                                |cfg| {
                                    cfg.launch.runtime_flags.high_perf_gpu =
                                        !cfg.launch.runtime_flags.high_perf_gpu;
                                },
                                None,
                            );
                        },
                    ))
                    .child(checkbox_option_row(
                        "set-adv-no-javaw",
                        t!("settings.launch_prefer_java_exe").to_string(),
                        prefer_java_exe,
                        tokens,
                        |_, _, cx| {
                            update_and_persist_config(
                                cx,
                                |cfg| {
                                    cfg.launch.runtime_flags.prefer_java_exe =
                                        !cfg.launch.runtime_flags.prefer_java_exe;
                                },
                                None,
                            );
                        },
                    ))
                    .child(checkbox_option_row(
                        "set-adv-lock-mem",
                        t!("settings.launch_lock_memory").to_string(),
                        lock_memory,
                        tokens,
                        |_, _, cx| {
                            update_and_persist_config(
                                cx,
                                |cfg| {
                                    cfg.launch.runtime_flags.lock_memory =
                                        !cfg.launch.runtime_flags.lock_memory;
                                },
                                None,
                            );
                        },
                    )),
            ),
    )
}

fn option_row(
    label: String,
    desc: Option<&'static str>,
    control: impl IntoElement,
    tokens: ThemeTokens,
) -> impl IntoElement {
    div()
        .w_full()
        .flex()
        .flex_row()
        .items_start()
        .gap(px(16.0))
        .child(
            div()
                .w(px(136.0))
                .flex_shrink_0()
                .pt(px(8.0))
                .flex()
                .flex_col()
                .gap(px(3.0))
                .child(text_span(
                    label,
                    13.0,
                    FontWeight::MEDIUM,
                    tokens.text_primary,
                ))
                .when_some(desc, |col, d| {
                    col.child(text_span(d, 11.0, FontWeight::NORMAL, tokens.text_muted))
                }),
        )
        .child(div().flex_1().min_w_0().child(control))
}

fn recessed_unit_input(
    state: &gpui_kit::Entity<gpui_kit::component::input::InputState>,
    unit: &'static str,
    mono: SharedString,
    tokens: ThemeTokens,
) -> impl IntoElement {
    div()
        .w(px(116.0))
        .h(px(34.0))
        .px(px(10.0))
        .rounded(LayoutTokens::radius_sm())
        .bg(tokens.surface_input)
        .border_1()
        .border_color(tokens.border_card)
        .flex()
        .flex_row()
        .items_center()
        .gap(px(6.0))
        .child(
            div().flex_1().min_w_0().child(
                Input::new(state)
                    .appearance(false)
                    .bordered(false)
                    .focus_bordered(false),
            ),
        )
        .child(mono_span(
            unit.to_owned(),
            mono,
            11.5,
            FontWeight::NORMAL,
            tokens.text_muted,
        ))
}

fn checkbox_option_row(
    id: &'static str,
    label: String,
    checked: bool,
    tokens: ThemeTokens,
    on_click: impl Fn(&gpui_kit::ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    h_row(10.0)
        .id(id)
        .py(px(3.0))
        .cursor_pointer()
        .on_click(on_click)
        .child(
            div()
                .size(px(16.0))
                .flex_shrink_0()
                .rounded(px(4.5))
                .bg(if checked {
                    tokens.accent
                } else {
                    tokens.surface_input
                })
                .border_1()
                .border_color(if checked {
                    tokens.accent
                } else {
                    tokens.border_strong
                })
                .flex()
                .items_center()
                .justify_center()
                .when(checked, |el| {
                    el.child(
                        Icon::new(IconName::Check)
                            .size(px(11.0))
                            .text_color(tokens.accent_fg),
                    )
                }),
        )
        .child(text_span(
            label,
            13.0,
            FontWeight::NORMAL,
            tokens.text_primary,
        ))
}

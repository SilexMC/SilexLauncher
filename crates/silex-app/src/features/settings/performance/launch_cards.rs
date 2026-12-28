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

use crate::features::settings::SettingsPage;
use crate::features::settings::performance::{
    collapsible_card, h_row, mono_span, text_span, v_col,
};
use crate::features::settings::store::update_and_persist_config;
use crate::state::AppState;
use crate::ui::theme::{LayoutTokens, ThemeTokens};

/// 渲染可折叠「启动选项」卡片（窗口大小、启动器可见性、自定义信息）。
pub(super) fn render_launch_options_card(
    page: &SettingsPage,
    tokens: ThemeTokens,
    mono: SharedString,
    window: &mut Window,
    cx: &mut Context<SettingsPage>,
) -> impl IntoElement {
    let entity = cx.entity().clone();
    collapsible_card(
        "set-launch-options-toggle",
        t!("settings.launch_options_title").to_string(),
        page.launch_options_open,
        280.0,
        tokens,
        window,
        cx,
        move |_, _, cx| {
            entity.update(cx, |this, cx| {
                this.launch_options_open = !this.launch_options_open;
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
                    .child(Select::new(&page.window_size_select).w_full())
                    .when(page.window_size_custom, |col| {
                        col.child(
                            h_row(8.0)
                                .child(recessed_unit_input(
                                    &page.window_width_input,
                                    "px",
                                    mono.clone(),
                                    tokens,
                                ))
                                .child(text_span("×", 13.0, FontWeight::MEDIUM, tokens.text_muted))
                                .child(recessed_unit_input(
                                    &page.window_height_input,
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
                Select::new(&page.launcher_visibility_select).w_full(),
                tokens,
            ))
            .child(option_row(
                t!("settings.launch_custom_info").to_string(),
                None,
                recessed_input_box(&page.custom_info_input, tokens),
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
        let launch = &cx.global::<AppState>().config.launch;
        (
            launch.high_perf_gpu,
            launch.prefer_java_exe,
            launch.lock_memory,
        )
    };
    let entity = cx.entity().clone();

    collapsible_card(
        "set-adv-launch-toggle",
        t!("settings.advanced_launch_title").to_string(),
        page.advanced_launch_open,
        360.0,
        tokens,
        window,
        cx,
        move |_, _, cx| {
            entity.update(cx, |this, cx| {
                this.advanced_launch_open = !this.advanced_launch_open;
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
                recessed_input_box(&page.jvm_args_input, tokens),
                tokens,
            ))
            .child(option_row(
                t!("settings.launch_game_args").to_string(),
                None,
                recessed_input_box(&page.game_args_input, tokens),
                tokens,
            ))
            .child(option_row(
                t!("settings.launch_pre_command").to_string(),
                None,
                recessed_input_box(&page.pre_launch_cmd_input, tokens),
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
                                |cfg| cfg.launch.high_perf_gpu = !cfg.launch.high_perf_gpu,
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
                                |cfg| cfg.launch.prefer_java_exe = !cfg.launch.prefer_java_exe,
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
                                |cfg| cfg.launch.lock_memory = !cfg.launch.lock_memory,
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

fn recessed_input_box(
    state: &gpui_kit::Entity<gpui_kit::component::input::InputState>,
    tokens: ThemeTokens,
) -> impl IntoElement {
    div()
        .w_full()
        .h(px(36.0))
        .px(px(10.0))
        .rounded(LayoutTokens::radius_sm())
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

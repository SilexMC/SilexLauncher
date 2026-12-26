//! 设置页「启动」分区视图（游戏内存 + 启动选项 + 可折叠高级启动选项）。

use gpui_kit::assets::IconName;
use gpui_kit::component::input::Input;
use gpui_kit::component::select::Select;
use gpui_kit::component::slider::Slider;
use gpui_kit::component::{ActiveTheme as _, Icon};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, Context, Div, FontWeight, Hsla, InteractiveElement, IntoElement, ParentElement,
    SharedString, StatefulInteractiveElement, Styled, Window, div, px, relative,
};
use rust_i18n::t;

use std::time::{Duration, Instant};

use crate::components::SectionCard;
use crate::pages::settings::SettingsPage;
use crate::pages::settings::general::{section_heading, shadowed_card};
use crate::state::AppState;
use crate::state::settings::update_and_persist_config;
use crate::theme::{LayoutTokens, SilexTheme, ThemeTokens};
use silex_core::platform::memory::{SystemMemoryInfo, probe_system_memory};

const MEM_REFRESH_INTERVAL: Duration = Duration::from_secs(2);

fn h_row(gap: f32) -> Div {
    div().flex().flex_row().items_center().gap(px(gap))
}

fn v_col(gap: f32) -> Div {
    div().flex().flex_col().gap(px(gap))
}

fn text_span(text: impl Into<String>, size: f32, weight: FontWeight, color: Hsla) -> Div {
    div()
        .text_size(px(size))
        .font_weight(weight)
        .text_color(color)
        .child(text.into())
}

fn mono_span(text: String, mono: SharedString, size: f32, weight: FontWeight, color: Hsla) -> Div {
    div()
        .font_family(mono)
        .text_size(px(size))
        .font_weight(weight)
        .text_color(color)
        .child(text)
}

/// 渲染「启动」设置区：游戏内存卡片 + 启动选项卡片 + 可折叠高级启动选项卡片。
pub(crate) fn render_performance_section(
    page: &mut SettingsPage,
    cx: &mut Context<SettingsPage>,
) -> impl IntoElement {
    let tokens = SilexTheme::tokens(cx);
    let mono = cx.theme().mono_font_family.clone();

    if page.sys_memory_updated_at.elapsed() >= MEM_REFRESH_INTERVAL {
        page.sys_memory = probe_system_memory();
        page.sys_memory_updated_at = Instant::now();
    }

    v_col(16.0)
        .child(section_heading(
            t!("settings.cat_performance").to_string(),
            tokens,
        ))
        .child(shadowed_card(
            render_memory_card(page, tokens, mono.clone(), cx),
            tokens,
        ))
        .child(render_launch_options_card(page, tokens, mono, cx))
        .child(render_advanced_launch_card(page, tokens, cx))
}

fn render_memory_card(
    page: &SettingsPage,
    tokens: ThemeTokens,
    mono: SharedString,
    cx: &mut Context<SettingsPage>,
) -> impl IntoElement {
    let sys_mem = page.sys_memory;
    let auto_rec = sys_mem.map(|m| m.recommend(None));
    let xmx_gb = if page.memory_auto {
        auto_rec
            .map(|r| r.max_mb as f32 / 1024.0)
            .unwrap_or(page.memory_max_mb as f32 / 1024.0)
    } else {
        page.memory_max_mb as f32 / 1024.0
    };
    let xms_gb = if page.memory_auto {
        auto_rec
            .map(|r| r.min_mb as f32 / 1024.0)
            .unwrap_or(page.memory_min_mb as f32 / 1024.0)
    } else {
        page.memory_min_mb as f32 / 1024.0
    };
    let alloc_gb = if page.memory_auto {
        xmx_gb
    } else if let Some(m) = sys_mem {
        let avail_gb = m.available_mb as f32 / 1024.0;
        xmx_gb.min(avail_gb.max(0.5))
    } else {
        xmx_gb
    };
    let auto_summary = if page.memory_auto {
        sys_mem.zip(auto_rec).map(|(m, rec)| {
            t!(
                "settings.memory_auto_summary",
                total = format!("{:.1}", m.total_mb as f32 / 1024.0),
                avail = format!("{:.1}", m.available_mb as f32 / 1024.0),
                rec = format!("{:.1}", rec.max_mb as f32 / 1024.0)
            )
            .to_string()
        })
    } else {
        None
    };

    SectionCard::new()
        .title(t!("settings.memory_title").to_string())
        .child(
            v_col(10.0)
                .child(render_radio_row(
                    "set-mem-radio-auto",
                    t!("settings.memory_auto").to_string(),
                    page.memory_auto,
                    tokens,
                    cx.listener(|this, _, _, cx| {
                        this.memory_auto = true;
                        update_and_persist_config(
                            cx,
                            |cfg| cfg.launch.memory_auto = true,
                            None,
                        );
                        cx.notify();
                    }),
                ))
                .child(render_radio_row(
                    "set-mem-radio-custom",
                    t!("settings.memory_custom").to_string(),
                    !page.memory_auto,
                    tokens,
                    cx.listener(|this, _, _, cx| {
                        this.memory_auto = false;
                        update_and_persist_config(
                            cx,
                            |cfg| cfg.launch.memory_auto = false,
                            None,
                        );
                        cx.notify();
                    }),
                )),
        )
        .child(
            v_col(12.0)
                .pt(px(4.0))
                .child(render_slider_row(
                    t!("settings.memory_max_label").to_string(),
                    &page.xmx_slider,
                    page.memory_auto,
                    format!("{xmx_gb:.1} G"),
                    tokens,
                    mono.clone(),
                ))
                .child(render_slider_row(
                    t!("settings.memory_init_label").to_string(),
                    &page.xms_slider,
                    page.memory_auto,
                    format!("{xms_gb:.1} G"),
                    tokens,
                    mono.clone(),
                )),
        )
        .child(
            v_col(6.0)
                .child(render_proto_memory_bar(sys_mem, alloc_gb, tokens, mono))
                .when_some(auto_summary, |col, summary| {
                    col.child(text_span(
                        summary,
                        11.5,
                        FontWeight::NORMAL,
                        tokens.text_muted,
                    ))
                }),
        )
}

fn render_launch_options_card(
    page: &SettingsPage,
    tokens: ThemeTokens,
    mono: SharedString,
    cx: &mut Context<SettingsPage>,
) -> impl IntoElement {
    let open = page.launch_options_open;
    let chevron = if open {
        IconName::ChevronUp
    } else {
        IconName::ChevronDown
    };

    div()
        .w_full()
        .rounded(LayoutTokens::radius_card())
        .bg(tokens.surface_card)
        .border_1()
        .border_color(tokens.border_card)
        .shadow(tokens.shadow_card())
        .flex()
        .flex_col()
        .child(
            h_row(8.0)
                .id("set-launch-options-toggle")
                .px(px(18.0))
                .py(px(15.0))
                .justify_between()
                .cursor_pointer()
                .on_click(cx.listener(|this, _, _, cx| {
                    this.launch_options_open = !this.launch_options_open;
                    cx.notify();
                }))
                .child(text_span(
                    "启动选项",
                    14.0,
                    FontWeight::SEMIBOLD,
                    tokens.text_strong,
                ))
                .child(
                    Icon::new(chevron)
                        .size(px(16.0))
                        .text_color(tokens.text_muted),
                ),
        )
        .when(open, |card| {
            card.child(
                v_col(14.0)
                    .px(px(18.0))
                    .pb(px(18.0))
                    .pt(px(14.0))
                    .border_t_1()
                    .border_color(tokens.border_subtle)
                    .child(option_row(
                        "窗口大小",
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
                                        .child(text_span(
                                            "×",
                                            13.0,
                                            FontWeight::MEDIUM,
                                            tokens.text_muted,
                                        ))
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
                        "启动器可见性",
                        None,
                        Select::new(&page.launcher_visibility_select).w_full(),
                        tokens,
                    ))
                    .child(option_row(
                        "自定义信息",
                        None,
                        recessed_input_box(&page.custom_info_input, tokens),
                        tokens,
                    )),
            )
        })
}

fn render_advanced_launch_card(
    page: &SettingsPage,
    tokens: ThemeTokens,
    cx: &mut Context<SettingsPage>,
) -> impl IntoElement {
    let open = page.advanced_launch_open;
    let chevron = if open {
        IconName::ChevronUp
    } else {
        IconName::ChevronDown
    };
    let (high_perf_gpu, prefer_java_exe, lock_memory) = {
        let launch = &cx.global::<AppState>().config.launch;
        (
            launch.high_perf_gpu,
            launch.prefer_java_exe,
            launch.lock_memory,
        )
    };

    div()
        .w_full()
        .rounded(LayoutTokens::radius_card())
        .bg(tokens.surface_card)
        .border_1()
        .border_color(tokens.border_card)
        .shadow(tokens.shadow_card())
        .flex()
        .flex_col()
        .child(
            h_row(8.0)
                .id("set-adv-launch-toggle")
                .px(px(18.0))
                .py(px(15.0))
                .justify_between()
                .cursor_pointer()
                .on_click(cx.listener(|this, _, _, cx| {
                    this.advanced_launch_open = !this.advanced_launch_open;
                    cx.notify();
                }))
                .child(text_span(
                    t!("settings.advanced_launch_title").to_string(),
                    14.0,
                    FontWeight::SEMIBOLD,
                    tokens.text_strong,
                ))
                .child(
                    Icon::new(chevron)
                        .size(px(16.0))
                        .text_color(tokens.text_muted),
                ),
        )
        .when(open, |card| {
            card.child(
                v_col(14.0)
                    .px(px(18.0))
                    .pb(px(18.0))
                    .pt(px(14.0))
                    .border_t_1()
                    .border_color(tokens.border_subtle)
                    .child(option_row(
                        "JVM 参数头部",
                        None,
                        recessed_input_box(&page.jvm_args_input, tokens),
                        tokens,
                    ))
                    .child(option_row(
                        "游戏参数尾部",
                        None,
                        recessed_input_box(&page.game_args_input, tokens),
                        tokens,
                    ))
                    .child(option_row(
                        "启动前执行命令",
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
                                "要求 Java 使用高性能显卡",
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
                                "使用 java.exe 而不是 javaw.exe",
                                prefer_java_exe,
                                tokens,
                                |_, _, cx| {
                                    update_and_persist_config(
                                        cx,
                                        |cfg| {
                                            cfg.launch.prefer_java_exe = !cfg.launch.prefer_java_exe
                                        },
                                        None,
                                    );
                                },
                            ))
                            .child(checkbox_option_row(
                                "set-adv-lock-mem",
                                "锁定内存分配 (-Xms = -Xmx)",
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
        })
}

fn option_row(
    label: &'static str,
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
    label: &'static str,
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

fn render_radio_row(
    id: &'static str,
    label: String,
    selected: bool,
    tokens: ThemeTokens,
    on_click: impl Fn(&gpui_kit::ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    h_row(10.0)
        .id(id)
        .cursor_pointer()
        .on_click(on_click)
        .child(
            div()
                .size(px(18.0))
                .rounded_full()
                .border_2()
                .border_color(if selected {
                    tokens.accent
                } else {
                    tokens.border_strong
                })
                .flex()
                .items_center()
                .justify_center()
                .when(selected, |ring| {
                    ring.child(div().size(px(8.0)).rounded_full().bg(tokens.accent))
                }),
        )
        .child(text_span(
            label,
            13.5,
            FontWeight::SEMIBOLD,
            if selected {
                tokens.text_strong
            } else {
                tokens.text_primary
            },
        ))
}

fn render_slider_row(
    label: String,
    state: &gpui_kit::Entity<gpui_kit::component::slider::SliderState>,
    disabled: bool,
    value_text: String,
    tokens: ThemeTokens,
    mono: SharedString,
) -> impl IntoElement {
    let fg = if disabled {
        tokens.text_muted
    } else {
        tokens.text_primary
    };
    h_row(16.0)
        .w_full()
        .child(div().w(px(140.0)).flex_shrink_0().child(text_span(
            label,
            13.0,
            FontWeight::MEDIUM,
            fg,
        )))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .when(disabled, |el| el.opacity(0.45))
                .child(Slider::new(state).disabled(disabled)),
        )
        .child(
            div()
                .w(px(54.0))
                .flex_shrink_0()
                .flex()
                .justify_end()
                .child(mono_span(value_text, mono, 13.0, FontWeight::SEMIBOLD, fg)),
        )
}

fn render_proto_memory_bar(
    sys_mem: Option<SystemMemoryInfo>,
    alloc_gb: f32,
    tokens: ThemeTokens,
    mono: SharedString,
) -> impl IntoElement {
    let (sys_pct, game_pct, usage_text) = if let Some(m) = sys_mem {
        let total_gb = (m.total_mb as f32 / 1024.0).max(0.1);
        let used_gb = m.used_mb() as f32 / 1024.0;
        let sys_pct = (used_gb / total_gb).clamp(0.0, 1.0);
        let game_pct = (alloc_gb / total_gb).clamp(0.0, 1.0 - sys_pct);
        (
            sys_pct,
            game_pct,
            format!("{used_gb:.1} GiB / {total_gb:.1} GiB"),
        )
    } else {
        (0.0, 0.0, "-- / --".to_owned())
    };

    v_col(8.0)
        .pt(px(10.0))
        .child(
            h_row(8.0)
                .justify_between()
                .child(text_span(
                    t!("settings.memory_used_installed").to_string(),
                    12.0,
                    FontWeight::NORMAL,
                    tokens.text_muted,
                ))
                .child(text_span(
                    t!("settings.memory_game_alloc").to_string(),
                    12.0,
                    FontWeight::NORMAL,
                    tokens.text_muted,
                )),
        )
        .child(
            div()
                .w_full()
                .h(px(7.0))
                .rounded_full()
                .bg(tokens.surface_pill_track)
                .overflow_hidden()
                .flex()
                .flex_row()
                .child(div().h_full().w(relative(sys_pct)).bg(tokens.accent))
                .child(
                    div()
                        .h_full()
                        .w(relative(game_pct))
                        .bg(tokens.accent.opacity(0.42)),
                ),
        )
        .child(
            h_row(8.0)
                .justify_between()
                .child(mono_span(
                    usage_text,
                    mono.clone(),
                    14.0,
                    FontWeight::BOLD,
                    tokens.text_strong,
                ))
                .child(mono_span(
                    format!("{alloc_gb:.1} GiB"),
                    mono,
                    14.0,
                    FontWeight::BOLD,
                    tokens.text_strong,
                )),
        )
}

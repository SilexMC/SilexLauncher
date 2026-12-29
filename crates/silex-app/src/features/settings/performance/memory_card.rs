//! 设置页「启动」分区：游戏内存分配卡片与系统内存占用条。

use gpui_kit::component::slider::Slider;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, Context, FontWeight, InteractiveElement, IntoElement, ParentElement, SharedString,
    StatefulInteractiveElement, Styled, Window, div, px, relative,
};
use rust_i18n::t;
use silex_core::sys::memory::SystemMemoryInfo;

use crate::features::settings::SettingsPage;
use crate::features::settings::performance::{h_row, mono_span, text_span, v_col};
use crate::features::settings::store::update_and_persist_config;
use crate::ui::theme::ThemeTokens;
use crate::ui::widgets::SectionCard;

/// 渲染游戏内存分配卡片（自动/手动单选、最大/初始滑块及系统内存条）。
pub(super) fn render_memory_card(
    page: &SettingsPage,
    tokens: ThemeTokens,
    mono: SharedString,
    cx: &mut Context<SettingsPage>,
) -> impl IntoElement {
    let launch = &page.launch;
    let sys_mem = launch.sys_memory;
    let auto_rec = sys_mem.map(|m| m.recommend(None));
    let xmx_gb = if launch.memory_auto {
        auto_rec
            .map(|r| r.max_mb as f32 / 1024.0)
            .unwrap_or(launch.memory_max_mb as f32 / 1024.0)
    } else {
        launch.memory_max_mb as f32 / 1024.0
    };
    let xms_gb = if launch.memory_auto {
        auto_rec
            .map(|r| r.min_mb as f32 / 1024.0)
            .unwrap_or(launch.memory_min_mb as f32 / 1024.0)
    } else {
        launch.memory_min_mb as f32 / 1024.0
    };
    let alloc_gb = if launch.memory_auto {
        xmx_gb
    } else if let Some(m) = sys_mem {
        let avail_gb = m.available_mb as f32 / 1024.0;
        xmx_gb.min(avail_gb.max(0.5))
    } else {
        xmx_gb
    };
    let auto_summary = if launch.memory_auto {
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
                    launch.memory_auto,
                    tokens,
                    cx.listener(|this, _, _, cx| {
                        this.launch.memory_auto = true;
                        update_and_persist_config(cx, |cfg| cfg.launch.memory_auto = true, None);
                        cx.notify();
                    }),
                ))
                .child(render_radio_row(
                    "set-mem-radio-custom",
                    t!("settings.memory_custom").to_string(),
                    !launch.memory_auto,
                    tokens,
                    cx.listener(|this, _, _, cx| {
                        this.launch.memory_auto = false;
                        update_and_persist_config(cx, |cfg| cfg.launch.memory_auto = false, None);
                        cx.notify();
                    }),
                )),
        )
        .child(
            v_col(12.0)
                .pt(px(4.0))
                .child(render_slider_row(
                    t!("settings.memory_max_label").to_string(),
                    &launch.xmx_slider,
                    launch.memory_auto,
                    format!("{xmx_gb:.1} G"),
                    tokens,
                    mono.clone(),
                ))
                .child(render_slider_row(
                    t!("settings.memory_init_label").to_string(),
                    &launch.xms_slider,
                    launch.memory_auto,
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

//! 设置页「性能」分区视图（1:1 对齐冻结原型图 8）。

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::slider::Slider;
use gpui_kit::component::{ActiveTheme as _, Icon};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Context, Div, FontWeight, Hsla, InteractiveElement, IntoElement, ParentElement, SharedString,
    StatefulInteractiveElement, Styled, div, px, relative,
};
use rust_i18n::t;

use crate::components::SectionCard;
use crate::pages::settings::SettingsPage;
use crate::pages::settings::general::{section_heading, shadowed_card};
use crate::state::{AppState, NavRoute};
use crate::theme::{LayoutTokens, SilexTheme, ThemeTokens};

const PREVIEW_TOTAL_MEM_GB: f32 = 15.7;
const PREVIEW_SYS_USED_GB: f32 = 10.1;
const AUTO_ALLOC_MEM_GB: f32 = 3.6;

fn h_row(gap: f32) -> Div {
    div().flex().flex_row().items_center().gap(px(gap))
}

fn v_col(gap: f32) -> Div {
    div().flex().flex_col().gap(px(gap))
}

fn text_span(text: String, size: f32, weight: FontWeight, color: Hsla) -> Div {
    div()
        .text_size(px(size))
        .font_weight(weight)
        .text_color(color)
        .child(text)
}

fn mono_span(text: String, mono: SharedString, size: f32, weight: FontWeight, color: Hsla) -> Div {
    div()
        .font_family(mono)
        .text_size(px(size))
        .font_weight(weight)
        .text_color(color)
        .child(text)
}

/// 渲染「性能」设置区：游戏内存单选+滑块+三段条与可折叠高级启动选项卡片。
pub(crate) fn render_performance_section(
    page: &SettingsPage,
    cx: &mut Context<SettingsPage>,
) -> impl IntoElement {
    let tokens = SilexTheme::tokens(cx);
    let mono = cx.theme().mono_font_family.clone();

    v_col(16.0)
        .child(section_heading(
            t!("settings.cat_performance").to_string(),
            tokens,
        ))
        .child(shadowed_card(
            render_memory_card(page, tokens, mono, cx),
            tokens,
        ))
        .child(render_advanced_launch_card(page, tokens, cx))
}

fn render_memory_card(
    page: &SettingsPage,
    tokens: ThemeTokens,
    mono: SharedString,
    cx: &mut Context<SettingsPage>,
) -> impl IntoElement {
    let xmx_gb = if page.memory_auto {
        4.0
    } else {
        page.memory_max_mb as f32 / 1024.0
    };
    let xms_gb = if page.memory_auto {
        0.5
    } else {
        page.memory_min_mb as f32 / 1024.0
    };
    let alloc_gb = if page.memory_auto {
        AUTO_ALLOC_MEM_GB
    } else {
        xmx_gb.min((PREVIEW_TOTAL_MEM_GB - PREVIEW_SYS_USED_GB).max(0.5))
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
        .child(render_proto_memory_bar(alloc_gb, tokens, mono))
}

fn render_radio_row(
    id: &'static str,
    label: String,
    selected: bool,
    tokens: ThemeTokens,
    on_click: impl Fn(&gpui_kit::ClickEvent, &mut gpui_kit::Window, &mut gpui_kit::App) + 'static,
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
    alloc_gb: f32,
    tokens: ThemeTokens,
    mono: SharedString,
) -> impl IntoElement {
    let sys_pct = (PREVIEW_SYS_USED_GB / PREVIEW_TOTAL_MEM_GB).clamp(0.0, 1.0);
    let game_pct = (alloc_gb / PREVIEW_TOTAL_MEM_GB).clamp(0.0, 1.0 - sys_pct);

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
                    format!("{PREVIEW_SYS_USED_GB:.1} GiB / {PREVIEW_TOTAL_MEM_GB:.1} GiB"),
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

fn render_advanced_launch_card(
    page: &SettingsPage,
    tokens: ThemeTokens,
    cx: &mut Context<SettingsPage>,
) -> impl IntoElement {
    let open = page.advanced_launch_open;
    let chevron = if open {
        IconName::ChevronDown
    } else {
        IconName::ChevronRight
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
                    tokens.accent,
                ))
                .child(Icon::new(chevron).size(px(16.0)).text_color(tokens.accent)),
        )
        .when(open, |card| {
            card.child(
                v_col(12.0)
                    .px(px(18.0))
                    .pb(px(16.0))
                    .pt(px(12.0))
                    .border_t_1()
                    .border_color(tokens.border_subtle)
                    .child(text_span(
                        t!("settings.advanced_launch_desc").to_string(),
                        12.5,
                        FontWeight::NORMAL,
                        tokens.text_secondary,
                    ))
                    .child(
                        div().flex().flex_row().child(
                            Button::new("set-perf-open-versions")
                                .primary()
                                .label(t!("settings.performance_open_versions").to_string())
                                .on_click(|_, _, cx| AppState::set_route(cx, NavRoute::Instances)),
                        ),
                    ),
            )
        })
}

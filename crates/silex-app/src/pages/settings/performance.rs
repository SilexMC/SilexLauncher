//! 设置页「性能」分区视图：游戏内存三段可视化条、自定义内存档位与可折叠高级启动选项。

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::{ActiveTheme as _, Disableable, Icon};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Context, Div, FontWeight, Hsla, InteractiveElement, IntoElement, ParentElement, SharedString,
    StatefulInteractiveElement, Styled, div, px,
};
use rust_i18n::t;

use crate::components::{MemoryBar, MemorySegments, SectionCard};
use crate::pages::settings::SettingsPage;
use crate::pages::settings::general::{choice_pill, section_heading, shadowed_card};
use crate::state::{AppState, NavRoute};
use crate::theme::{LayoutTokens, SilexTheme, ThemeTokens};

const PREVIEW_TOTAL_MEM_MB: u64 = 16_384;
const PREVIEW_SYS_USED_MB: u64 = 5_120;
const AUTO_ALLOC_MEM_MB: u64 = 4_096;
const MIN_XMX_MB: u32 = 1_024;
const MAX_XMX_MB: u32 = 12_288;
const MIN_XMS_MB: u32 = 256;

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

/// 渲染「性能」设置区：游戏内存可视化卡片与可折叠高级启动选项卡片。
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
    let alloc_mb = if page.memory_auto {
        AUTO_ALLOC_MEM_MB
    } else {
        u64::from(page.memory_max_mb)
    };
    let segments = MemorySegments::from_mb(PREVIEW_TOTAL_MEM_MB, PREVIEW_SYS_USED_MB, alloc_mb);
    let free_mb = PREVIEW_TOTAL_MEM_MB.saturating_sub(PREVIEW_SYS_USED_MB.saturating_add(alloc_mb));
    let avail_gb = (PREVIEW_TOTAL_MEM_MB.saturating_sub(PREVIEW_SYS_USED_MB)) as f32 / 1024.0;
    let total_gb = PREVIEW_TOTAL_MEM_MB as f32 / 1024.0;
    let avail_text = format!(
        "{} {:.1} / {:.0} GiB",
        t!("settings.memory_available_prefix"),
        avail_gb,
        total_gb
    );

    SectionCard::new()
        .title(t!("settings.memory_title").to_string())
        .subtitle(t!("settings.memory_desc").to_string())
        .header_right(mono_span(
            avail_text,
            mono.clone(),
            12.0,
            FontWeight::NORMAL,
            tokens.text_secondary,
        ))
        .child(
            h_row(8.0)
                .child(choice_pill(
                    "set-mem-mode-auto",
                    t!("settings.memory_auto").to_string(),
                    page.memory_auto,
                    tokens,
                    cx.listener(|this, _, _, cx| {
                        this.memory_auto = true;
                        cx.notify();
                    }),
                ))
                .child(choice_pill(
                    "set-mem-mode-custom",
                    t!("settings.memory_custom").to_string(),
                    !page.memory_auto,
                    tokens,
                    cx.listener(|this, _, _, cx| {
                        this.memory_auto = false;
                        cx.notify();
                    }),
                )),
        )
        .child(MemoryBar::new(
            segments,
            format!(
                "{} {:.1} GiB",
                t!("home.mem_system"),
                PREVIEW_SYS_USED_MB as f32 / 1024.0
            ),
            format!(
                "{} {:.1} GiB",
                t!("home.mem_game"),
                alloc_mb as f32 / 1024.0
            ),
            format!("{} {:.1} GiB", t!("home.mem_free"), free_mb as f32 / 1024.0),
        ))
        .when(!page.memory_auto, |card| {
            card.child(render_memory_custom_controls(page, tokens, mono, cx))
        })
}

fn render_memory_custom_controls(
    page: &SettingsPage,
    tokens: ThemeTokens,
    mono: SharedString,
    cx: &mut Context<SettingsPage>,
) -> impl IntoElement {
    let presets = [(2048_u32, "2G"), (4096, "4G"), (6144, "6G"), (8192, "8G")];
    let (cur_max, cur_min) = (page.memory_max_mb, page.memory_min_mb);

    v_col(12.0)
        .pt(px(6.0))
        .border_t_1()
        .border_color(tokens.border_subtle)
        .child(
            v_col(8.0)
                .child(
                    h_row(8.0)
                        .justify_between()
                        .child(text_span(
                            t!("settings.memory_max_label").to_string(),
                            12.5,
                            FontWeight::MEDIUM,
                            tokens.text_primary,
                        ))
                        .child(mono_span(
                            format!("{cur_max} MiB"),
                            mono.clone(),
                            12.5,
                            FontWeight::SEMIBOLD,
                            tokens.accent,
                        )),
                )
                .child(
                    h_row(8.0)
                        .flex_wrap()
                        .child(
                            Button::new("set-mem-xmx-minus")
                                .label("-512")
                                .disabled(cur_max <= MIN_XMX_MB)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.memory_max_mb =
                                        this.memory_max_mb.saturating_sub(512).max(MIN_XMX_MB);
                                    this.memory_min_mb = this.memory_min_mb.min(this.memory_max_mb);
                                    cx.notify();
                                })),
                        )
                        .children(presets.into_iter().map(|(mb, label)| {
                            choice_pill(
                                ("set-mem-preset", mb as usize),
                                label.to_owned(),
                                cur_max == mb,
                                tokens,
                                cx.listener(move |this, _, _, cx| {
                                    this.memory_max_mb = mb;
                                    this.memory_min_mb = this.memory_min_mb.min(mb);
                                    cx.notify();
                                }),
                            )
                        }))
                        .child(
                            Button::new("set-mem-xmx-plus")
                                .label("+512")
                                .disabled(cur_max >= MAX_XMX_MB)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.memory_max_mb =
                                        this.memory_max_mb.saturating_add(512).min(MAX_XMX_MB);
                                    cx.notify();
                                })),
                        ),
                ),
        )
        .child(
            h_row(12.0)
                .justify_between()
                .child(
                    h_row(8.0)
                        .child(text_span(
                            t!("settings.memory_min_label").to_string(),
                            12.5,
                            FontWeight::MEDIUM,
                            tokens.text_primary,
                        ))
                        .child(mono_span(
                            format!("{cur_min} MiB"),
                            mono,
                            12.5,
                            FontWeight::SEMIBOLD,
                            tokens.text_secondary,
                        )),
                )
                .child(
                    h_row(8.0)
                        .child(
                            Button::new("set-mem-xms-minus")
                                .label("-256")
                                .disabled(cur_min <= MIN_XMS_MB)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.memory_min_mb =
                                        this.memory_min_mb.saturating_sub(256).max(MIN_XMS_MB);
                                    cx.notify();
                                })),
                        )
                        .child(
                            Button::new("set-mem-xms-plus")
                                .label("+256")
                                .disabled(cur_min >= cur_max)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.memory_min_mb = this
                                        .memory_min_mb
                                        .saturating_add(256)
                                        .min(this.memory_max_mb);
                                    cx.notify();
                                })),
                        ),
                ),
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
                .py(px(14.0))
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
                        .text_color(tokens.text_secondary),
                ),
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
                                .on_click(|_, _, cx| AppState::set_route(cx, NavRoute::Versions)),
                        ),
                    ),
            )
        })
}

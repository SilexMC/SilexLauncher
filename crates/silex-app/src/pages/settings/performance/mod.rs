//! 设置页「启动」分区视图（游戏内存 + 启动选项 + 可折叠高级启动选项）。

mod launch_cards;
mod memory_card;

use std::time::{Duration, Instant};

use gpui_kit::assets::IconName;
use gpui_kit::component::{ActiveTheme as _, Icon};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, ClickEvent, Context, Div, FontWeight, Hsla, InteractiveElement, IntoElement,
    ParentElement, SharedString, StatefulInteractiveElement, Styled, Window, div, px,
};
use rust_i18n::t;

use crate::pages::settings::SettingsPage;
use crate::pages::settings::general::{section_heading, shadowed_card};
use crate::theme::{LayoutTokens, SilexTheme, ThemeTokens};
use silex_core::platform::memory::probe_system_memory;

const MEM_REFRESH_INTERVAL: Duration = Duration::from_secs(2);

pub(super) fn h_row(gap: f32) -> Div {
    div().flex().flex_row().items_center().gap(px(gap))
}

pub(super) fn v_col(gap: f32) -> Div {
    div().flex().flex_col().gap(px(gap))
}

pub(super) fn text_span(
    text: impl Into<String>,
    size: f32,
    weight: FontWeight,
    color: Hsla,
) -> Div {
    div()
        .text_size(px(size))
        .font_weight(weight)
        .text_color(color)
        .child(text.into())
}

pub(super) fn mono_span(
    text: String,
    mono: SharedString,
    size: f32,
    weight: FontWeight,
    color: Hsla,
) -> Div {
    div()
        .font_family(mono)
        .text_size(px(size))
        .font_weight(weight)
        .text_color(color)
        .child(text)
}

/// 可折叠设置分组卡片公共外壳（标题栏 + 展开指示箭头 + 展开态内容区）。
pub(crate) fn collapsible_card(
    toggle_id: &'static str,
    title: impl Into<String>,
    open: bool,
    tokens: ThemeTokens,
    on_toggle: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    body: impl IntoElement,
) -> impl IntoElement {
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
                .id(toggle_id)
                .px(px(18.0))
                .py(px(15.0))
                .justify_between()
                .cursor_pointer()
                .on_click(on_toggle)
                .child(text_span(
                    title,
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
        .when(open, |card| card.child(body))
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
            memory_card::render_memory_card(page, tokens, mono.clone(), cx),
            tokens,
        ))
        .child(launch_cards::render_launch_options_card(
            page, tokens, mono, cx,
        ))
        .child(launch_cards::render_advanced_launch_card(page, tokens, cx))
}

//! 设置页「启动」分区视图（游戏内存 + 启动选项 + 可折叠高级启动选项）。

mod launch_cards;
mod memory_card;

use std::time::{Duration, Instant};

use gpui_kit::assets::IconName;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, ClickEvent, Context, Div, FontWeight, Hsla, InteractiveElement, IntoElement,
    ParentElement, SharedString, StatefulInteractiveElement, Styled, Transformation, Window, div,
    px, radians,
};
use rust_i18n::t;

use crate::features::settings::SettingsPage;
use crate::features::settings::general::{section_heading, shadowed_card};
use crate::ui::theme::{LayoutTokens, SilexTheme, ThemeTokens};
use crate::ui::widgets::motion::accordion_progress;
use silex_core::sys::memory::probe_system_memory;

const MEM_REFRESH_INTERVAL: Duration = Duration::from_secs(2);

pub(in crate::features::settings) fn h_row(gap: f32) -> Div {
    div().flex().flex_row().items_center().gap(px(gap))
}

pub(in crate::features::settings) fn v_col(gap: f32) -> Div {
    div().flex().flex_col().gap(px(gap))
}

pub(in crate::features::settings) fn text_span(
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

pub(in crate::features::settings) fn mono_span(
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

/// 可折叠设置卡片头部与动画配置。
pub(in crate::features::settings) struct CollapsibleCardSpec {
    pub(in crate::features::settings) toggle_id: &'static str,
    pub(in crate::features::settings) title: String,
    pub(in crate::features::settings) open: bool,
    pub(in crate::features::settings) max_body_h: f32,
    pub(in crate::features::settings) tokens: ThemeTokens,
}

/// 可折叠设置分组卡片公共外壳（弹簧展开/收起 + 180° 旋转指示箭头 + 悬停高亮圆角）。
pub(in crate::features::settings) fn collapsible_card(
    spec: CollapsibleCardSpec,
    window: &mut Window,
    cx: &mut App,
    on_toggle: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    body: impl IntoElement,
) -> impl IntoElement {
    let CollapsibleCardSpec {
        toggle_id,
        title,
        open,
        max_body_h,
        tokens,
    } = spec;
    let anim_id: SharedString = format!("{toggle_id}-accordion-anim").into();
    let expand_progress = accordion_progress(anim_id, open, window, cx);
    let show_body = open || expand_progress > 0.01;
    let is_animating = !open || expand_progress < 0.995;
    let card_group: SharedString = format!("{toggle_id}-group").into();

    div()
        .group(card_group.clone())
        .w_full()
        .rounded(LayoutTokens::radius_card())
        .bg(tokens.surface_card)
        .border_1()
        .border_color(if open {
            tokens.accent.opacity(0.42)
        } else {
            tokens.border_card
        })
        .hover(move |s| s.border_color(tokens.accent.opacity(0.55)))
        .shadow(tokens.shadow_card())
        .flex()
        .flex_col()
        .child(
            h_row(8.0)
                .id(toggle_id)
                .px(px(18.0))
                .py(px(15.0))
                .when(show_body, |el| el.rounded_t(LayoutTokens::radius_card()))
                .when(!show_body, |el| el.rounded(LayoutTokens::radius_card()))
                .justify_between()
                .cursor_pointer()
                .hover(move |s| s.bg(tokens.accent_soft.opacity(0.32)))
                .on_click(on_toggle)
                .child(
                    text_span(
                        title,
                        14.0,
                        FontWeight::SEMIBOLD,
                        if open {
                            tokens.accent
                        } else {
                            tokens.text_strong
                        },
                    )
                    .group_hover(card_group.clone(), move |s| s.text_color(tokens.accent)),
                )
                .child(
                    gpui_kit::svg()
                        .path(IconName::ChevronDown.path())
                        .size(px(16.0))
                        .text_color(if open {
                            tokens.accent
                        } else {
                            tokens.text_muted
                        })
                        .group_hover(card_group, move |s| s.text_color(tokens.accent))
                        .with_transformation(Transformation::rotate(radians(
                            std::f32::consts::PI * expand_progress,
                        ))),
                ),
        )
        .when(show_body, |card| {
            card.child(
                div()
                    .w_full()
                    .opacity(expand_progress)
                    .mt(px(-8.0 * (1.0 - expand_progress)))
                    .when(is_animating, |el| {
                        el.max_h(px(max_body_h * expand_progress)).overflow_hidden()
                    })
                    .child(body),
            )
        })
}

/// 渲染「启动」设置区：游戏内存卡片 + 启动选项卡片 + 可折叠高级启动选项卡片。
pub(super) fn render_performance_section(
    page: &mut SettingsPage,
    window: &mut Window,
    cx: &mut Context<SettingsPage>,
) -> impl IntoElement {
    let tokens = SilexTheme::tokens(cx);
    let mono = cx.theme().mono_font_family.clone();

    if page.launch.sys_memory_updated_at.elapsed() >= MEM_REFRESH_INTERVAL {
        page.launch.sys_memory = probe_system_memory();
        page.launch.sys_memory_updated_at = Instant::now();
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
            page, tokens, mono, window, cx,
        ))
        .child(launch_cards::render_advanced_launch_card(
            page, tokens, window, cx,
        ))
}

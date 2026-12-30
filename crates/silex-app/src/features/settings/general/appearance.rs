//! 设置页「主题」外观分区视图。

use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::select::Select;
use gpui_kit::component::slider::Slider;
use gpui_kit::component::switch::Switch;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Context, Div, FontWeight, IntoElement, ParentElement, SharedString, Styled, div, px,
};
use rust_i18n::t;

use crate::app::AppState;
use crate::features::settings::SettingsPage;
use crate::features::settings::general::{group_title, section_card_shell, section_heading};
use crate::ui::theme::{AccentId, SilexTheme, SilexThemeMode, ThemeTokens, WindowBackdropMode};

fn setting_row() -> Div {
    div()
        .w_full()
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .gap(px(16.0))
}

fn setting_row_label(label: String, tokens: ThemeTokens) -> impl IntoElement {
    div()
        .text_size(px(13.5))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(tokens.text_primary)
        .child(label)
}

/// 渲染「主题」设置区：严格对齐冻结原型图 11（不含启动器背景）。
pub(in crate::features::settings) fn render_theme_section(
    page: &SettingsPage,
    cx: &mut Context<SettingsPage>,
) -> impl IntoElement {
    let theme = SilexTheme::current(cx);
    let tokens = theme.tokens;
    let mono = cx.theme().mono_font_family.clone();

    div()
        .flex()
        .flex_col()
        .gap(px(14.0))
        .child(section_heading(
            t!("settings.cat_theme").to_string(),
            tokens,
        ))
        .child(group_title(
            t!("settings.theme_appearance_group").to_string(),
            tokens,
        ))
        .child(render_appearance_card(
            page.theme.follow_system_theme,
            theme.mode,
            theme.accent,
            tokens,
            cx,
        ))
        .child(group_title(
            t!("settings.theme_accent_group").to_string(),
            tokens,
        ))
        .child(render_accent_card(page, theme.accent, tokens))
        .child(group_title(
            t!("settings.theme_backdrop_group").to_string(),
            tokens,
        ))
        .child(render_backdrop_card(
            page,
            theme.backdrop,
            theme.backdrop_opacity,
            mono,
            tokens,
        ))
}

/// 渲染外观模式子卡片（跟随系统开关 + 深浅色切换）。
fn render_appearance_card(
    follow_system: bool,
    cur_mode: SilexThemeMode,
    cur_accent: AccentId,
    tokens: ThemeTokens,
    cx: &mut Context<SettingsPage>,
) -> impl IntoElement {
    section_card_shell(tokens)
        .child(
            setting_row()
                .child(setting_row_label(
                    t!("settings.theme_follow_system").to_string(),
                    tokens,
                ))
                .child(
                    Switch::new("set-theme-follow-system")
                        .checked(follow_system)
                        .on_change(cx.listener(|this, checked: &bool, window, cx| {
                            this.theme.follow_system_theme = *checked;
                            AppState::set_follow_system_theme(cx, *checked, window.appearance());
                            cx.notify();
                        })),
                ),
        )
        .when(!follow_system, |card| {
            card.child(
                setting_row()
                    .pt(px(12.0))
                    .border_t_1()
                    .border_color(tokens.border_subtle)
                    .child(setting_row_label(
                        t!("settings.theme_mode_row").to_string(),
                        tokens,
                    ))
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(10.0))
                            .child(
                                Button::new("set-theme-dark")
                                    .when(cur_mode == SilexThemeMode::Dark, ButtonVariants::primary)
                                    .label(t!("theme.dark").to_string())
                                    .on_click(move |_, _, cx| {
                                        AppState::set_theme(cx, SilexThemeMode::Dark, cur_accent);
                                    }),
                            )
                            .child(
                                Button::new("set-theme-light")
                                    .when(
                                        cur_mode == SilexThemeMode::Light,
                                        ButtonVariants::primary,
                                    )
                                    .label(t!("theme.light").to_string())
                                    .on_click(move |_, _, cx| {
                                        AppState::set_theme(cx, SilexThemeMode::Light, cur_accent);
                                    }),
                            ),
                    ),
            )
        })
}

/// 渲染强调色子卡片。
fn render_accent_card(
    page: &SettingsPage,
    cur_accent: AccentId,
    tokens: ThemeTokens,
) -> impl IntoElement {
    section_card_shell(tokens).child(
        setting_row()
            .child(setting_row_label(
                t!("settings.theme_accent_row").to_string(),
                tokens,
            ))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(10.0))
                    .child(
                        div()
                            .size(px(14.0))
                            .rounded_full()
                            .flex_shrink_0()
                            .bg(cur_accent.palette().main),
                    )
                    .child(
                        div()
                            .w(px(210.0))
                            .flex_shrink_0()
                            .child(Select::new(&page.theme.accent_select).w_full()),
                    ),
            ),
    )
}

/// 渲染窗口背景材质与不透明度子卡片。
fn render_backdrop_card(
    page: &SettingsPage,
    cur_backdrop: WindowBackdropMode,
    cur_opacity: f32,
    mono: SharedString,
    tokens: ThemeTokens,
) -> impl IntoElement {
    section_card_shell(tokens)
        .child(
            setting_row()
                .child(setting_row_label(
                    t!("settings.theme_backdrop_row").to_string(),
                    tokens,
                ))
                .child(
                    div()
                        .w(px(210.0))
                        .flex_shrink_0()
                        .child(Select::new(&page.theme.backdrop_select).w_full()),
                ),
        )
        .when(cur_backdrop.is_translucent(), |card| {
            let pct = (cur_opacity * 100.0).round() as u32;
            card.child(
                div()
                    .w_full()
                    .pt(px(12.0))
                    .border_t_1()
                    .border_color(tokens.border_subtle)
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(16.0))
                    .child(
                        div()
                            .w(px(140.0))
                            .flex_shrink_0()
                            .text_size(px(13.0))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(tokens.text_primary)
                            .child(t!("settings.theme_backdrop_opacity").to_string()),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(Slider::new(&page.theme.backdrop_opacity_slider)),
                    )
                    .child(
                        div()
                            .w(px(46.0))
                            .flex_shrink_0()
                            .flex()
                            .justify_end()
                            .font_family(mono)
                            .text_size(px(13.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(tokens.text_primary)
                            .child(format!("{pct}%")),
                    ),
            )
        })
}

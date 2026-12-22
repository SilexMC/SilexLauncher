//! 设置页「主题」与「关于」两个外观与信息分区视图。

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::select::Select;
use gpui_kit::component::switch::Switch;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{Context, FontWeight, IntoElement, ParentElement, Styled, div, px, svg};
use rust_i18n::t;

use crate::components::SectionCard;
use crate::pages::settings::SettingsPage;
use crate::pages::settings::general::{
    group_title, section_card_shell, section_heading, shadowed_card,
};
use crate::state::AppState;
use crate::theme::{LayoutTokens, SilexTheme, SilexThemeMode};

/// 渲染「主题」设置区：严格对齐冻结原型图 11（不含启动器背景）。
pub(crate) fn render_theme_section(
    page: &SettingsPage,
    cx: &mut Context<SettingsPage>,
) -> impl IntoElement {
    let theme = SilexTheme::current(cx);
    let tokens = theme.tokens;
    let cur_mode = theme.mode;
    let cur_accent = theme.accent;
    let follow_system = page.follow_system_theme;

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
        .child(
            section_card_shell(tokens)
                .child(
                    div()
                        .w_full()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap(px(16.0))
                        .child(
                            div()
                                .text_size(px(13.5))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(tokens.text_primary)
                                .child(t!("settings.theme_follow_system").to_string()),
                        )
                        .child(
                            Switch::new("set-theme-follow-system")
                                .checked(follow_system)
                                .on_change(cx.listener(|this, checked: &bool, _, cx| {
                                    this.follow_system_theme = *checked;
                                    cx.notify();
                                })),
                        ),
                )
                .when(!follow_system, |card| {
                    card.child(
                        div()
                            .w_full()
                            .pt(px(12.0))
                            .border_t_1()
                            .border_color(tokens.border_subtle)
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .gap(px(16.0))
                            .child(
                                div()
                                    .text_size(px(13.5))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(tokens.text_primary)
                                    .child(t!("settings.theme_mode_row").to_string()),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(10.0))
                                    .child(
                                        Button::new("set-theme-dark")
                                            .when(cur_mode == SilexThemeMode::Dark, |b| b.primary())
                                            .label(t!("theme.dark").to_string())
                                            .on_click(move |_, _, cx| {
                                                AppState::set_theme(
                                                    cx,
                                                    SilexThemeMode::Dark,
                                                    cur_accent,
                                                );
                                            }),
                                    )
                                    .child(
                                        Button::new("set-theme-light")
                                            .when(cur_mode == SilexThemeMode::Light, |b| {
                                                b.primary()
                                            })
                                            .label(t!("theme.light").to_string())
                                            .on_click(move |_, _, cx| {
                                                AppState::set_theme(
                                                    cx,
                                                    SilexThemeMode::Light,
                                                    cur_accent,
                                                );
                                            }),
                                    ),
                            ),
                    )
                }),
        )
        .child(group_title(
            t!("settings.theme_accent_group").to_string(),
            tokens,
        ))
        .child(
            section_card_shell(tokens).child(
                div()
                    .w_full()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap(px(16.0))
                    .child(
                        div()
                            .text_size(px(13.5))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(tokens.text_primary)
                            .child(t!("settings.theme_accent_row").to_string()),
                    )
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
                                    .child(Select::new(&page.accent_select).w_full()),
                            ),
                    ),
            ),
        )
}

/// 渲染「关于」设置区：版本信息、安全隐私声明与核心技术栈致谢。
pub(crate) fn render_about_section(cx: &mut Context<SettingsPage>) -> impl IntoElement {
    let tokens = SilexTheme::tokens(cx);
    let credits = [
        (
            "GPUI / gpui-kit",
            t!("settings.about_credit_gpui").to_string(),
        ),
        (
            "mc-authkit",
            t!("settings.about_credit_authkit").to_string(),
        ),
        (
            "Tokio & Reqwest",
            t!("settings.about_credit_tokio").to_string(),
        ),
        (
            "keyring & rust-i18n",
            t!("settings.about_credit_keyring").to_string(),
        ),
    ];

    div()
        .flex()
        .flex_col()
        .gap(px(16.0))
        .child(section_heading(
            t!("settings.cat_about").to_string(),
            tokens,
        ))
        .child(
            div()
                .w_full()
                .px(px(24.0))
                .py(px(26.0))
                .rounded(LayoutTokens::radius_hero())
                .bg(tokens.surface_card)
                .border_1()
                .border_color(tokens.border_card)
                .shadow(tokens.shadow_card())
                .flex()
                .flex_col()
                .items_center()
                .gap(px(10.0))
                .child(
                    div()
                        .size(px(64.0))
                        .rounded(LayoutTokens::radius_hero())
                        .bg(tokens.accent_soft)
                        .border_1()
                        .border_color(tokens.accent)
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(
                            svg()
                                .path(crate::assets::SILEX_LOGO_PATH)
                                .size(px(44.0))
                                .text_color(tokens.accent),
                        ),
                )
                .child(
                    div()
                        .text_size(px(20.0))
                        .font_weight(FontWeight::BOLD)
                        .text_color(tokens.text_strong)
                        .child(format!("{} {}", t!("app.title"), t!("app.version_tag"))),
                )
                .child(
                    div()
                        .text_size(px(12.5))
                        .text_color(tokens.text_secondary)
                        .child(t!("settings.about_tagline").to_string()),
                )
                .child(
                    div()
                        .text_size(px(11.5))
                        .text_color(tokens.text_muted)
                        .child(t!("settings.about_license").to_string()),
                )
                .child(
                    div().pt(px(4.0)).child(
                        Button::new("set-about-github")
                            .icon(IconName::ExternalLink)
                            .label(t!("settings.about_github").to_string())
                            .on_click(|_, _, cx| {
                                cx.open_url("https://github.com/SilexMC/SilexLauncher");
                            }),
                    ),
                ),
        )
        .child(shadowed_card(
            SectionCard::new()
                .title(t!("settings.about_privacy_title").to_string())
                .child(
                    div()
                        .text_size(px(12.5))
                        .text_color(tokens.text_secondary)
                        .child(t!("settings.about_privacy_desc").to_string()),
                ),
            tokens,
        ))
        .child(shadowed_card(
            SectionCard::new()
                .title(t!("settings.about_credits_title").to_string())
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(8.0))
                        .children(credits.into_iter().map(|(name, desc)| {
                            div()
                                .w_full()
                                .px(px(12.0))
                                .py(px(8.0))
                                .rounded(LayoutTokens::radius_sm())
                                .bg(tokens.surface_card_hover)
                                .flex()
                                .flex_row()
                                .items_center()
                                .justify_between()
                                .gap(px(12.0))
                                .child(
                                    div()
                                        .text_size(px(12.5))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(tokens.text_strong)
                                        .child(name),
                                )
                                .child(
                                    div()
                                        .text_size(px(12.0))
                                        .text_color(tokens.text_secondary)
                                        .child(desc),
                                )
                        })),
                ),
            tokens,
        ))
}

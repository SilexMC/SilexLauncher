//! 设置页「主题」与「关于」两个外观与信息分区视图。

use gpui_kit::{
    Context, FontWeight, InteractiveElement, IntoElement, ParentElement,
    StatefulInteractiveElement, Styled, div, px,
};
use rust_i18n::t;

use crate::components::{SectionCard, StatusBadge, Tone};
use crate::pages::settings::SettingsPage;
use crate::pages::settings::general::{choice_pill, section_heading};
use crate::state::AppState;
use crate::theme::{AccentId, LayoutTokens, SilexTheme, SilexThemeMode};

/// 渲染「主题」设置区：明暗模式与 8 种预设强调色热切换。
pub(crate) fn render_theme_section(cx: &mut Context<SettingsPage>) -> impl IntoElement {
    let theme = SilexTheme::current(cx);
    let tokens = theme.tokens;
    let cur_mode = theme.mode;
    let cur_accent = theme.accent;

    div()
        .flex()
        .flex_col()
        .gap(px(16.0))
        .child(section_heading(
            t!("settings.cat_theme").to_string(),
            tokens,
        ))
        .child(
            SectionCard::new()
                .title(t!("settings.theme_mode").to_string())
                .subtitle(t!("settings.theme_mode_desc").to_string())
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .gap(px(10.0))
                        .child(choice_pill(
                            "set-theme-dark",
                            t!("theme.dark").to_string(),
                            cur_mode == SilexThemeMode::Dark,
                            tokens,
                            move |_, _, cx| {
                                AppState::set_theme(cx, SilexThemeMode::Dark, cur_accent);
                            },
                        ))
                        .child(choice_pill(
                            "set-theme-light",
                            t!("theme.light").to_string(),
                            cur_mode == SilexThemeMode::Light,
                            tokens,
                            move |_, _, cx| {
                                AppState::set_theme(cx, SilexThemeMode::Light, cur_accent);
                            },
                        )),
                ),
        )
        .child(
            SectionCard::new()
                .title(t!("settings.accent_color").to_string())
                .subtitle(t!("settings.accent_color_desc").to_string())
                .child(
                    div().flex().flex_row().flex_wrap().gap(px(8.0)).children(
                        AccentId::all()
                            .iter()
                            .copied()
                            .enumerate()
                            .map(|(idx, acc)| {
                                let active = cur_accent == acc;
                                let dot_color = acc.palette().main;
                                let label = t!(acc.i18n_key()).to_string();
                                div()
                                    .id(("set-accent-swatch", idx))
                                    .h(px(LayoutTokens::CONTROL_H))
                                    .px(px(12.0))
                                    .rounded(LayoutTokens::radius_sm())
                                    .bg(if active {
                                        tokens.accent_soft
                                    } else {
                                        tokens.surface_card_hover
                                    })
                                    .border_1()
                                    .border_color(if active {
                                        tokens.accent
                                    } else {
                                        tokens.border_card
                                    })
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(8.0))
                                    .cursor_pointer()
                                    .on_click(move |_, _, cx| {
                                        AppState::set_theme(cx, cur_mode, acc);
                                    })
                                    .child(div().size(px(12.0)).rounded_full().bg(dot_color))
                                    .child(
                                        div()
                                            .text_size(px(12.5))
                                            .font_weight(if active {
                                                FontWeight::SEMIBOLD
                                            } else {
                                                FontWeight::NORMAL
                                            })
                                            .text_color(if active {
                                                tokens.accent
                                            } else {
                                                tokens.text_primary
                                            })
                                            .child(label),
                                    )
                            }),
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
            SectionCard::new()
                .title(t!("app.title").to_string())
                .subtitle(t!("settings.about_tagline").to_string())
                .header_right(
                    StatusBadge::new(format!("v{}", env!("CARGO_PKG_VERSION")))
                        .tone(Tone::Accent)
                        .with_dot(),
                )
                .child(
                    div()
                        .text_size(px(12.5))
                        .text_color(tokens.text_secondary)
                        .child(t!("settings.about_license").to_string()),
                ),
        )
        .child(
            SectionCard::new()
                .title(t!("settings.about_privacy_title").to_string())
                .child(
                    div()
                        .text_size(px(12.5))
                        .text_color(tokens.text_secondary)
                        .child(t!("settings.about_privacy_desc").to_string()),
                ),
        )
        .child(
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
        )
}

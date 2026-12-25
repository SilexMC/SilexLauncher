//! 设置页「主题」与「关于」两个外观与信息分区视图。

use gpui_kit::assets::IconName;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::Icon;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::select::Select;
use gpui_kit::component::slider::Slider;
use gpui_kit::component::switch::Switch;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{Context, FontWeight, IntoElement, ParentElement, Styled, div, px};
use rust_i18n::t;

use crate::pages::settings::SettingsPage;
use crate::pages::settings::general::{group_title, section_card_shell, section_heading};
use crate::state::AppState;
use crate::theme::{LayoutTokens, SilexTheme, SilexThemeMode, ThemeTokens};

/// 渲染「主题」设置区：严格对齐冻结原型图 11（不含启动器背景）。
pub(crate) fn render_theme_section(
    page: &SettingsPage,
    cx: &mut Context<SettingsPage>,
) -> impl IntoElement {
    let theme = SilexTheme::current(cx);
    let tokens = theme.tokens;
    let cur_mode = theme.mode;
    let cur_accent = theme.accent;
    let cur_backdrop = theme.backdrop;
    let cur_opacity = theme.backdrop_opacity;
    let follow_system = page.follow_system_theme;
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
        .child(group_title(
            t!("settings.theme_backdrop_group").to_string(),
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
                                .child(t!("settings.theme_backdrop_row").to_string()),
                        )
                        .child(
                            div()
                                .w(px(210.0))
                                .flex_shrink_0()
                                .child(Select::new(&page.backdrop_select).w_full()),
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
                                    .child(Slider::new(&page.backdrop_opacity_slider)),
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
                }),
        )
}

const REPO_URL: &str = "https://github.com/SilexMC/SilexLauncher";
const LICENSE_URL: &str = "https://github.com/SilexMC/SilexLauncher/blob/main/LICENSE";
const PCL_CE_URL: &str = "https://github.com/PCL-Community/PCL-CE";
const MODRINTH_APP_URL: &str = "https://github.com/modrinth/code";

/// 渲染「关于」设置区：严格对齐冻结原型（品牌头部 + 版权及法律声明 + 引用的项目）。
pub(crate) fn render_about_section(cx: &mut Context<SettingsPage>) -> impl IntoElement {
    let tokens = SilexTheme::tokens(cx);
    let mono = cx.theme().mono_font_family.clone();

    let legal_rows = [
        (
            "set-about-copyright",
            t!("settings.about_copyright_title").to_string(),
            t!("settings.about_copyright_desc").to_string(),
            REPO_URL,
        ),
        (
            "set-about-license",
            t!("settings.about_license_title").to_string(),
            t!("settings.about_license_desc").to_string(),
            LICENSE_URL,
        ),
    ];
    let credit_rows = [
        (
            "set-about-pcl-ce",
            "PCL CE".to_owned(),
            t!("settings.about_credit_pcl").to_string(),
            PCL_CE_URL,
        ),
        (
            "set-about-modrinth",
            "Modrinth App".to_owned(),
            t!("settings.about_credit_modrinth").to_string(),
            MODRINTH_APP_URL,
        ),
    ];

    div()
        .flex()
        .flex_col()
        .gap(px(14.0))
        .child(
            div()
                .flex()
                .flex_col()
                .items_start()
                .gap(px(8.0))
                .pb(px(6.0))
                .child(
                    div()
                        .size(px(52.0))
                        .rounded(px(13.0))
                        .bg(tokens.accent_soft)
                        .border_1()
                        .border_color(tokens.accent)
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(
                            Icon::new(IconName::Shield)
                                .size(px(28.0))
                                .text_color(tokens.accent),
                        ),
                )
                .child(
                    div()
                        .text_size(px(22.0))
                        .font_weight(FontWeight::BOLD)
                        .text_color(tokens.text_strong)
                        .child("SilexLauncher"),
                )
                .child(
                    div()
                        .font_family(mono)
                        .text_size(px(13.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(tokens.text_secondary)
                        .child("v0.1.0"),
                )
                .child(
                    Button::new("set-about-github")
                        .label(t!("settings.about_github").to_string())
                        .on_click(|_, _, cx| cx.open_url(REPO_URL)),
                ),
        )
        .child(group_title(
            t!("settings.about_legal_group").to_string(),
            tokens,
        ))
        .child(list_card(legal_rows, tokens))
        .child(group_title(
            t!("settings.about_credits_group").to_string(),
            tokens,
        ))
        .child(list_card(credit_rows, tokens))
}

/// 原型 `.set-list-card`：`4px 18px` 内边距，条目间以细分割线隔开，右侧「查看」按钮。
fn list_card(
    rows: impl IntoIterator<Item = (&'static str, String, String, &'static str)>,
    tokens: ThemeTokens,
) -> impl IntoElement {
    let rows: Vec<_> = rows.into_iter().collect();
    let last = rows.len().saturating_sub(1);

    div()
        .w_full()
        .px(px(18.0))
        .py(px(4.0))
        .rounded(LayoutTokens::radius_card())
        .bg(tokens.surface_card)
        .border_1()
        .border_color(tokens.border_card)
        .shadow(tokens.shadow_card())
        .flex()
        .flex_col()
        .children(
            rows.into_iter()
                .enumerate()
                .map(move |(idx, (id, title, desc, url))| {
                    div()
                        .w_full()
                        .py(px(13.0))
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap(px(16.0))
                        .when(idx != last, |row| {
                            row.border_b_1().border_color(tokens.border_subtle)
                        })
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap(px(3.0))
                                .min_w_0()
                                .child(
                                    div()
                                        .text_size(px(13.5))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(tokens.text_primary)
                                        .child(title),
                                )
                                .child(
                                    div()
                                        .text_size(px(12.0))
                                        .text_color(tokens.text_muted)
                                        .child(desc),
                                ),
                        )
                        .child(
                            Button::new(id)
                                .label(t!("settings.about_view").to_string())
                                .on_click(move |_, _, cx| cx.open_url(url)),
                        )
                }),
        )
}

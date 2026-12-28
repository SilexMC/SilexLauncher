//! 设置页「主题」与「关于」两个外观与信息分区视图。

use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::select::Select;
use gpui_kit::component::slider::Slider;
use gpui_kit::component::switch::Switch;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Context, Div, FontWeight, InteractiveElement, IntoElement, ParentElement, SharedString,
    StatefulInteractiveElement, Styled, div, px, rgb,
};
use rust_i18n::t;

use crate::pages::settings::SettingsPage;
use crate::pages::settings::general::{group_title, section_card_shell, section_heading};
use crate::state::AppState;
use crate::ui::theme::{
    AccentId, LayoutTokens, SilexTheme, SilexThemeMode, ThemeTokens, WindowBackdropMode,
};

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
pub(crate) fn render_theme_section(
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
            page.follow_system_theme,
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
                            this.follow_system_theme = *checked;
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
                                    .when(cur_mode == SilexThemeMode::Dark, |b| b.primary())
                                    .label(t!("theme.dark").to_string())
                                    .on_click(move |_, _, cx| {
                                        AppState::set_theme(cx, SilexThemeMode::Dark, cur_accent);
                                    }),
                            )
                            .child(
                                Button::new("set-theme-light")
                                    .when(cur_mode == SilexThemeMode::Light, |b| b.primary())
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
                            .child(Select::new(&page.accent_select).w_full()),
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
        })
}

const REPO_URL: &str = "https://github.com/SilexMC/SilexLauncher";
const LICENSE_URL: &str = "https://github.com/SilexMC/SilexLauncher/blob/main/LICENSE";
const MINECRAFT_USAGE_GUIDELINES_URL: &str = "https://www.minecraft.net/en-us/usage-guidelines";
const PCL_CE_URL: &str = "https://github.com/PCL-Community/PCL-CE";
const MODRINTH_APP_URL: &str = "https://github.com/modrinth/code";

/// 渲染「关于」设置区：严格对齐冻结原型（品牌头部 + 版权及法律声明 + 引用的项目）。
pub(crate) fn render_about_section(cx: &mut Context<SettingsPage>) -> impl IntoElement {
    let theme = SilexTheme::current(cx);
    let tokens = theme.tokens;
    let brand_orange = match theme.mode {
        SilexThemeMode::Dark => rgb(0xf97316),
        SilexThemeMode::Light => rgb(0xea580c),
    };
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
        (
            "set-about-disclaimer",
            t!("settings.about_disclaimer_title").to_string(),
            t!("settings.about_disclaimer_desc").to_string(),
            MINECRAFT_USAGE_GUIDELINES_URL,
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
        .h_full()
        .min_h_0()
        .flex()
        .flex_col()
        .gap(px(8.0))
        .child(
            div()
                .w_full()
                .flex()
                .flex_col()
                .items_center()
                .gap(px(4.0))
                .pt(px(8.0))
                .pb(px(4.0))
                .child(
                    div()
                        .id("set-about-wordmark-link")
                        .flex()
                        .flex_row()
                        .items_baseline()
                        .cursor_pointer()
                        .hover(|s| s.opacity(0.82))
                        .on_click(|_, _, cx| cx.open_url(REPO_URL))
                        .text_size(px(56.0))
                        .line_height(px(64.0))
                        .child(
                            div()
                                .font_weight(FontWeight::EXTRA_BOLD)
                                .text_color(brand_orange)
                                .child("Silex"),
                        )
                        .child(
                            div()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(tokens.text_strong)
                                .child("Launcher"),
                        ),
                )
                .child(
                    div()
                        .font_family(mono)
                        .text_size(px(13.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(tokens.text_secondary)
                        .child(format!("v{}", env!("CARGO_PKG_VERSION"))),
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
                    setting_row()
                        .py(px(8.0))
                        .when(idx != last, |row| {
                            row.border_b_1().border_color(tokens.border_subtle)
                        })
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap(px(3.0))
                                .min_w_0()
                                .child(setting_row_label(title, tokens))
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

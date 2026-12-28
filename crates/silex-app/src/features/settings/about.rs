//! 设置页「关于」分区视图：品牌头部、版权及法律声明与开源致谢。

use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::button::Button;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Context, Div, FontWeight, InteractiveElement, IntoElement, ParentElement,
    StatefulInteractiveElement, Styled, div, px, rgb,
};
use rust_i18n::t;

use crate::features::settings::SettingsPage;
use crate::features::settings::general::group_title;
use crate::ui::theme::{LayoutTokens, SilexTheme, SilexThemeMode, ThemeTokens};

const REPO_URL: &str = "https://github.com/SilexMC/SilexLauncher";
const LICENSE_URL: &str = "https://github.com/SilexMC/SilexLauncher/blob/main/LICENSE";
const MINECRAFT_USAGE_GUIDELINES_URL: &str = "https://www.minecraft.net/en-us/usage-guidelines";
const PCL_CE_URL: &str = "https://github.com/PCL-Community/PCL-CE";
const MODRINTH_APP_URL: &str = "https://github.com/modrinth/code";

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

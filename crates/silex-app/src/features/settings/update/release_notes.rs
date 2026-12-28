//! 设置页「更新」分区新版本 Release Notes Markdown 卡片视图。

use std::sync::Arc;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::text::{TextView, TextViewStyle};
use gpui_kit::component::{ActiveTheme as _, Icon};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Context, FontWeight, InteractiveElement, IntoElement, ParentElement, SharedString,
    StatefulInteractiveElement, Styled, div, px, rems,
};
use rust_i18n::t;
use silex_core::updater::ReleaseInfo;

use crate::features::settings::SettingsPage;
use crate::features::settings::general::section_card_shell;
use crate::features::settings::update::{RELEASES_PAGE_URL, format_bytes, tasks};
use crate::ui::theme::{LayoutTokens, ThemeTokens};

pub(super) fn render_available_card(
    release: &ReleaseInfo,
    mono: SharedString,
    tokens: ThemeTokens,
    cx: &mut Context<SettingsPage>,
) -> impl IntoElement {
    let page_entity = cx.entity().clone();
    let release_for_dl = release.clone();
    let html_url = release.html_url.clone();
    let date_label = release
        .published_at
        .as_deref()
        .map(|s| s.get(..10).unwrap_or(s).to_owned());
    let notes = {
        let trimmed = release.body.trim();
        if trimmed.is_empty() {
            t!("settings.update_notes_empty").to_string()
        } else {
            trimmed.to_owned()
        }
    };

    let is_dark = cx.theme().is_dark();
    let md_style = TextViewStyle {
        paragraph_gap: rems(0.45),
        heading_base_font_size: px(13.0),
        heading_font_size: Some(Arc::new(|level, base| match level {
            1 => px(15.5),
            2 => px(14.5),
            3 => px(13.5),
            _ => base,
        })),
        is_dark,
        ..TextViewStyle::default()
    };

    section_card_shell(tokens)
        .flex_1()
        .min_h_0()
        .child(
            div()
                .w_full()
                .flex_shrink_0()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .gap(px(12.0))
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(8.0))
                        .min_w_0()
                        .child(
                            Icon::new(IconName::Sparkles)
                                .size(px(16.0))
                                .text_color(tokens.accent),
                        )
                        .child(
                            div()
                                .text_size(px(14.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(tokens.text_primary)
                                .child(
                                    t!("settings.update_new_version_found", version = release.name)
                                        .to_string(),
                                ),
                        )
                        .when(release.prerelease, |row| {
                            row.child(
                                div()
                                    .px(px(7.0))
                                    .py(px(1.5))
                                    .rounded(LayoutTokens::radius_pill())
                                    .bg(tokens.surface_item_hover)
                                    .border_1()
                                    .border_color(tokens.border_subtle)
                                    .text_size(px(11.0))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(tokens.status_warning)
                                    .child(t!("settings.update_prerelease_badge").to_string()),
                            )
                        }),
                )
                .when_some(date_label, |row, date| {
                    row.child(
                        div()
                            .font_family(mono.clone())
                            .text_size(px(12.0))
                            .text_color(tokens.text_muted)
                            .flex_shrink_0()
                            .child(date),
                    )
                }),
        )
        .child(
            div()
                .id("set-update-release-notes")
                .w_full()
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .px(px(12.0))
                .py(px(10.0))
                .rounded(LayoutTokens::radius_sm())
                .bg(tokens.surface_item_hover)
                .border_1()
                .border_color(tokens.border_subtle)
                .text_size(px(12.5))
                .line_height(px(19.0))
                .text_color(tokens.text_secondary)
                .child(
                    TextView::markdown("set-update-release-notes-md", notes)
                        .selectable(true)
                        .style(md_style),
                ),
        )
        .child(
            div()
                .w_full()
                .flex_shrink_0()
                .pt(px(8.0))
                .border_t_1()
                .border_color(tokens.border_subtle)
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .gap(px(12.0))
                .child(match &release.asset {
                    Some(asset) => div()
                        .flex()
                        .flex_col()
                        .gap(px(2.0))
                        .min_w_0()
                        .child(
                            div()
                                .font_family(mono)
                                .text_size(px(12.0))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(tokens.text_primary)
                                .child(asset.name.clone()),
                        )
                        .when(asset.size > 0, |col| {
                            col.child(
                                div()
                                    .text_size(px(11.5))
                                    .text_color(tokens.text_muted)
                                    .child(format_bytes(asset.size)),
                            )
                        })
                        .into_any_element(),
                    None => div()
                        .text_size(px(12.0))
                        .text_color(tokens.status_warning)
                        .child(t!("settings.update_no_platform_asset").to_string())
                        .into_any_element(),
                })
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(8.0))
                        .flex_shrink_0()
                        .child(
                            Button::new("set-update-view-release-page")
                                .label(t!("settings.update_view_release").to_string())
                                .on_click(move |_, _, cx| cx.open_url(&html_url)),
                        )
                        .when(release.asset.is_some(), |row| {
                            row.child(
                                Button::new("set-update-download-apply-btn")
                                    .primary()
                                    .icon(IconName::Download)
                                    .label(t!("settings.update_download_and_install").to_string())
                                    .on_click(move |_, _, cx| {
                                        tasks::trigger_download_and_apply(
                                            page_entity.clone(),
                                            release_for_dl.clone(),
                                            cx,
                                        );
                                    }),
                            )
                        }),
                ),
        )
}

pub(super) fn render_error_card(
    message: &str,
    release: Option<&ReleaseInfo>,
    tokens: ThemeTokens,
    cx: &mut Context<SettingsPage>,
) -> impl IntoElement {
    let page_entity = cx.entity().clone();
    let fallback_url = release
        .map(|r| r.html_url.clone())
        .unwrap_or_else(|| RELEASES_PAGE_URL.to_owned());

    section_card_shell(tokens).child(
        div()
            .w_full()
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .gap(px(12.0))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_start()
                    .gap(px(10.0))
                    .min_w_0()
                    .child(
                        Icon::new(IconName::CircleAlert)
                            .size(px(18.0))
                            .text_color(tokens.status_danger),
                    )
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
                                    .child(t!("settings.update_error_title").to_string()),
                            )
                            .child(
                                div()
                                    .text_size(px(12.0))
                                    .text_color(tokens.text_muted)
                                    .child(message.to_owned()),
                            ),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(8.0))
                    .flex_shrink_0()
                    .child(
                        Button::new("set-update-error-open-github")
                            .label(t!("settings.update_open_github").to_string())
                            .on_click(move |_, _, cx| cx.open_url(&fallback_url)),
                    )
                    .child(
                        Button::new("set-update-retry-btn")
                            .primary()
                            .label(t!("settings.update_retry").to_string())
                            .on_click(move |_, _, cx| {
                                tasks::trigger_check_update(page_entity.clone(), cx);
                            }),
                    ),
            ),
    )
}

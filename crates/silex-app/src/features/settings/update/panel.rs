//! 设置页「更新」分区主卡片与状态机分支渲染。

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{Disableable as _, Icon};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{Context, FontWeight, IntoElement, ParentElement, SharedString, Styled, div, px};
use rust_i18n::t;
use silex_core::updater::ReleaseInfo;

use crate::features::settings::SettingsPage;
use crate::features::settings::general::section_card_shell;
use crate::features::settings::store::set_update_include_prerelease;
use crate::features::settings::update::release_notes::{
    render_available_section, render_error_section,
};
use crate::features::settings::update::{RELEASES_PAGE_URL, UpdaterUiState, format_bytes, tasks};
use crate::ui::theme::{LayoutTokens, ThemeTokens};
use crate::ui::widgets::progress::{ProgressBar, ProgressTone};

/// 渲染合并后的「更新」主卡片：顶部为版本与检查操作，底部按状态机直接在原卡片上拓展。
pub(super) fn render_update_card(
    page: &SettingsPage,
    mono: SharedString,
    tokens: ThemeTokens,
    cx: &mut Context<SettingsPage>,
) -> impl IntoElement {
    let current_version = format!("v{}", env!("CARGO_PKG_VERSION"));
    let busy = page.updater.state.is_busy();
    let expands_release_notes = matches!(page.updater.state, UpdaterUiState::Available { .. });

    section_card_shell(tokens)
        .when(expands_release_notes, |card| card.flex_1().min_h_0())
        .child(
            div()
                .w_full()
                .flex_shrink_0()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .gap(px(16.0))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(4.0))
                        .min_w_0()
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(8.0))
                                .child(
                                    div()
                                        .text_size(px(14.0))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(tokens.text_primary)
                                        .child("SilexLauncher"),
                                )
                                .child(
                                    div()
                                        .px(px(8.0))
                                        .py(px(2.0))
                                        .rounded(LayoutTokens::radius_pill())
                                        .bg(tokens.surface_item_hover)
                                        .border_1()
                                        .border_color(tokens.border_subtle)
                                        .font_family(mono.clone())
                                        .text_size(px(12.0))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(tokens.accent)
                                        .child(current_version),
                                ),
                        )
                        .child(
                            div()
                                .text_size(px(12.0))
                                .text_color(tokens.text_muted)
                                .child(t!("settings.update_manual_hint").to_string()),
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
                            Button::new("set-update-open-releases")
                                .icon(IconName::Globe)
                                .label(t!("settings.update_open_github").to_string())
                                .on_click(|_, _, cx| cx.open_url(RELEASES_PAGE_URL)),
                        )
                        .child(
                            Button::new("set-update-check-btn")
                                .primary()
                                .icon(IconName::RefreshCw)
                                .label(if matches!(page.updater.state, UpdaterUiState::Checking) {
                                    t!("settings.update_checking").to_string()
                                } else {
                                    t!("settings.update_check_now").to_string()
                                })
                                .disabled(busy)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    tasks::trigger_check_update(this, cx);
                                })),
                        ),
                ),
        )
        .child(
            div()
                .w_full()
                .flex_shrink_0()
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
                        .flex()
                        .flex_col()
                        .gap(px(2.0))
                        .min_w_0()
                        .child(
                            div()
                                .text_size(px(13.0))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(tokens.text_primary)
                                .child(t!("settings.update_include_prerelease").to_string()),
                        )
                        .child(
                            div()
                                .text_size(px(12.0))
                                .text_color(tokens.text_muted)
                                .child(t!("settings.update_include_prerelease_desc").to_string()),
                        ),
                )
                .child(
                    Switch::new("set-update-include-prerelease")
                        .checked(page.updater.include_prerelease)
                        .disabled(busy)
                        .on_change(cx.listener(|this, checked: &bool, _, cx| {
                            let include = *checked;
                            this.updater.include_prerelease = include;
                            set_update_include_prerelease(cx, include);
                            cx.notify();
                        })),
                ),
        )
        .child(render_status_section(page, mono, tokens, cx))
}

/// 根据当前更新状态机渲染卡片底部拓展区。
fn render_status_section(
    page: &SettingsPage,
    mono: SharedString,
    tokens: ThemeTokens,
    cx: &mut Context<SettingsPage>,
) -> impl IntoElement {
    match &page.updater.state {
        UpdaterUiState::Idle => render_simple_status(
            IconName::Info,
            tokens.text_muted,
            t!("settings.update_idle_title").to_string(),
            t!("settings.update_idle_desc").to_string(),
            tokens,
        )
        .into_any_element(),

        UpdaterUiState::Checking => render_simple_status(
            IconName::RefreshCw,
            tokens.accent,
            t!("settings.update_checking_title").to_string(),
            t!("settings.update_checking_desc").to_string(),
            tokens,
        )
        .into_any_element(),

        UpdaterUiState::UpToDate { latest_tag } => render_simple_status(
            IconName::CircleCheck,
            tokens.status_success,
            t!("settings.update_up_to_date_title").to_string(),
            t!("settings.update_up_to_date_desc", version = latest_tag).to_string(),
            tokens,
        )
        .into_any_element(),

        UpdaterUiState::NoReleases => render_simple_status(
            IconName::Info,
            tokens.text_secondary,
            t!("settings.update_no_releases_title").to_string(),
            t!("settings.update_no_releases_desc").to_string(),
            tokens,
        )
        .into_any_element(),

        UpdaterUiState::Available { release } => {
            render_available_section(release, mono, tokens, cx).into_any_element()
        }

        UpdaterUiState::Downloading {
            release,
            downloaded,
            total,
        } => render_downloading_section(release, *downloaded, *total, mono, tokens, cx)
            .into_any_element(),

        UpdaterUiState::Applying { release } => render_simple_status(
            IconName::Sparkles,
            tokens.accent,
            t!("settings.update_applying_title", version = release.tag_name).to_string(),
            t!("settings.update_applying_desc").to_string(),
            tokens,
        )
        .into_any_element(),

        UpdaterUiState::Error { message, release } => {
            render_error_section(message, release.as_deref(), tokens, cx).into_any_element()
        }
    }
}

fn render_simple_status(
    icon: IconName,
    icon_color: gpui_kit::Hsla,
    title: String,
    desc: String,
    tokens: ThemeTokens,
) -> impl IntoElement {
    div()
        .w_full()
        .flex_shrink_0()
        .pt(px(12.0))
        .border_t_1()
        .border_color(tokens.border_subtle)
        .flex()
        .flex_row()
        .items_center()
        .gap(px(12.0))
        .child(Icon::new(icon).size(px(18.0)).text_color(icon_color))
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
}

fn render_downloading_section(
    release: &ReleaseInfo,
    downloaded: u64,
    total: Option<u64>,
    mono: SharedString,
    tokens: ThemeTokens,
    cx: &mut Context<SettingsPage>,
) -> impl IntoElement {
    let ratio = total
        .filter(|t| *t > 0)
        .map_or(0.0, |t| (downloaded as f32 / t as f32).clamp(0.0, 1.0));
    let pct = (ratio * 100.0).round() as u32;
    let progress_text = match total {
        Some(t) if t > 0 => format!(
            "{} / {} ({pct}%)",
            format_bytes(downloaded),
            format_bytes(t)
        ),
        _ => format_bytes(downloaded),
    };

    div()
        .w_full()
        .flex_shrink_0()
        .pt(px(12.0))
        .border_t_1()
        .border_color(tokens.border_subtle)
        .flex()
        .flex_col()
        .gap(px(12.0))
        .child(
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
                        .flex_col()
                        .gap(px(3.0))
                        .min_w_0()
                        .child(
                            div()
                                .text_size(px(13.5))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(tokens.text_primary)
                                .child(
                                    t!(
                                        "settings.update_downloading_title",
                                        version = release.tag_name
                                    )
                                    .to_string(),
                                ),
                        )
                        .child(
                            div()
                                .font_family(mono)
                                .text_size(px(12.0))
                                .text_color(tokens.text_muted)
                                .child(progress_text),
                        ),
                )
                .child(
                    Button::new("set-update-cancel-download")
                        .icon(IconName::X)
                        .label(t!("settings.update_cancel_download").to_string())
                        .on_click(cx.listener(|this, _, _, cx| {
                            tasks::cancel_update_download(this, cx);
                        })),
                ),
        )
        .child(
            ProgressBar::new(ratio)
                .id("set-update-download-progress")
                .tone(ProgressTone::Accent)
                .height(7.0),
        )
}

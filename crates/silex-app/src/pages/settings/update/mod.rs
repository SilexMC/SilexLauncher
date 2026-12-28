//! 设置页「更新」分区视图：手动检查 GitHub Releases 并由用户自主决定是否下载更新。

pub(crate) mod tasks;

use std::sync::Arc;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::text::{TextView, TextViewStyle};
use gpui_kit::component::{ActiveTheme as _, Disableable as _, Icon};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Context, FontWeight, InteractiveElement, IntoElement, ParentElement, SharedString,
    StatefulInteractiveElement, Styled, div, px, rems,
};
use rust_i18n::t;
use silex_core::updater::ReleaseInfo;

use crate::pages::settings::SettingsPage;
use crate::pages::settings::general::{group_title, section_card_shell, section_heading};
use crate::state::settings::set_update_include_prerelease;
use crate::ui::theme::{LayoutTokens, SilexTheme, ThemeTokens};
use crate::ui::widgets::progress::{ProgressBar, ProgressTone};

const RELEASES_PAGE_URL: &str = "https://github.com/SilexMC/SilexLauncher/releases";

/// 设置页「更新」分区的显式状态机（仅由用户手动交互驱动）。
#[derive(Debug, Clone, Default)]
pub(crate) enum UpdaterUiState {
    /// 初始态：尚未手动检查过更新。
    #[default]
    Idle,
    /// 正在向 GitHub Releases API 查询最新版本。
    Checking,
    /// 当前已是最新可用版本。
    UpToDate {
        /// 远端最新可用标签名。
        latest_tag: String,
    },
    /// 仓库目前没有符合条件的公开 Release。
    NoReleases,
    /// 检测到新版本，等待用户决定是否下载安装。
    Available {
        /// 新版本元数据与平台资产信息。
        release: Box<ReleaseInfo>,
    },
    /// 正在流式下载更新包。
    Downloading {
        /// 目标版本元数据。
        release: Box<ReleaseInfo>,
        /// 已下载字节数。
        downloaded: u64,
        /// 总字节数（未知时为 `None`）。
        total: Option<u64>,
    },
    /// 正在校验文件、替换主程序并准备重启。
    Applying {
        /// 目标版本元数据。
        release: Box<ReleaseInfo>,
    },
    /// 检查、下载或替换过程中发生错误。
    Error {
        /// 错误诊断详情。
        message: String,
        /// 若在下载/替换阶段失败，保留目标版本以便重试或打开网页。
        release: Option<Box<ReleaseInfo>>,
    },
}

/// 渲染「更新」设置区。
pub(crate) fn render_update_section(
    page: &SettingsPage,
    cx: &mut Context<SettingsPage>,
) -> impl IntoElement {
    let tokens = SilexTheme::tokens(cx);
    let mono = cx.theme().mono_font_family.clone();

    div()
        .h_full()
        .min_h_0()
        .flex()
        .flex_col()
        .gap(px(14.0))
        .child(section_heading(
            t!("settings.cat_update").to_string(),
            tokens,
        ))
        .child(group_title(
            t!("settings.update_current_group").to_string(),
            tokens,
        ))
        .child(render_check_card(page, mono.clone(), tokens, cx))
        .child(group_title(
            t!("settings.update_status_group").to_string(),
            tokens,
        ))
        .child(render_status_card(page, mono, tokens, cx))
}

/// 渲染「当前版本与手动检查」卡片。
fn render_check_card(
    page: &SettingsPage,
    mono: SharedString,
    tokens: ThemeTokens,
    cx: &mut Context<SettingsPage>,
) -> impl IntoElement {
    let current_version = format!("v{}", env!("CARGO_PKG_VERSION"));
    let busy = matches!(
        page.update_state,
        UpdaterUiState::Checking
            | UpdaterUiState::Downloading { .. }
            | UpdaterUiState::Applying { .. }
    );
    let page_entity = cx.entity().clone();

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
                                        .font_family(mono)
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
                                .label(if matches!(page.update_state, UpdaterUiState::Checking) {
                                    t!("settings.update_checking").to_string()
                                } else {
                                    t!("settings.update_check_now").to_string()
                                })
                                .disabled(busy)
                                .on_click(move |_, _, cx| {
                                    tasks::trigger_check_update(page_entity.clone(), cx);
                                }),
                        ),
                ),
        )
        .child(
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
                        .checked(page.update_include_prerelease)
                        .disabled(busy)
                        .on_change(cx.listener(|this, checked: &bool, _, cx| {
                            let include = *checked;
                            this.update_include_prerelease = include;
                            set_update_include_prerelease(cx, include);
                            cx.notify();
                        })),
                ),
        )
}

/// 根据当前更新状态机渲染结果或进度卡片。
fn render_status_card(
    page: &SettingsPage,
    mono: SharedString,
    tokens: ThemeTokens,
    cx: &mut Context<SettingsPage>,
) -> impl IntoElement {
    match &page.update_state {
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
            render_available_card(release, mono, tokens, cx).into_any_element()
        }

        UpdaterUiState::Downloading {
            release,
            downloaded,
            total,
        } => render_downloading_card(release, *downloaded, *total, mono, tokens, cx)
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
            render_error_card(message, release.as_deref(), tokens, cx).into_any_element()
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
    section_card_shell(tokens).child(
        div()
            .w_full()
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
            ),
    )
}

fn render_available_card(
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

fn render_downloading_card(
    release: &ReleaseInfo,
    downloaded: u64,
    total: Option<u64>,
    mono: SharedString,
    tokens: ThemeTokens,
    cx: &mut Context<SettingsPage>,
) -> impl IntoElement {
    let page_entity = cx.entity().clone();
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

    section_card_shell(tokens)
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
                        .on_click(move |_, _, cx| {
                            tasks::cancel_update_download(page_entity.clone(), cx);
                        }),
                ),
        )
        .child(
            ProgressBar::new(ratio)
                .id("set-update-download-progress")
                .tone(ProgressTone::Accent)
                .height(7.0),
        )
}

fn render_error_card(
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

fn format_bytes(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = KB * 1024.0;
    const GB: f64 = MB * 1024.0;
    let b = bytes as f64;
    if b >= GB {
        format!("{:.2} GB", b / GB)
    } else if b >= MB {
        format!("{:.1} MB", b / MB)
    } else if b >= KB {
        format!("{:.1} KB", b / KB)
    } else {
        format!("{bytes} B")
    }
}

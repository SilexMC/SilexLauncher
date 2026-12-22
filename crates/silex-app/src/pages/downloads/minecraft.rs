//! Minecraft 原版清单浏览、分类筛选与安装确认视图。

use std::collections::HashSet;

use gpui_kit::assets::IconName;
use gpui_kit::component::Icon;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::Input;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Context, FontWeight, InteractiveElement, IntoElement, ParentElement,
    StatefulInteractiveElement, Styled, div, px,
};
use rust_i18n::t;
use silex_core::minecraft::{VersionEntry, VersionType};

use crate::components::{
    EmptyState, InlineHint, SectionCard, StatusBadge, SubTabBar, SubTabItem, Tone,
};
use crate::pages::downloads::DownloadsPage;
use crate::state::AppState;
use crate::state::downloads::{ManifestFilterTab, actions as download_actions};
use crate::theme::{LayoutTokens, SilexTheme, ThemeTokens};

/// 渲染 Minecraft 原版下载主区域（清单列表或单版本安装确认视图）。
pub(crate) fn render_minecraft_view(
    page: &DownloadsPage,
    cx: &mut Context<DownloadsPage>,
) -> impl IntoElement {
    let selected = cx
        .global::<AppState>()
        .downloads
        .read(cx)
        .selected_version_id
        .clone();

    if let Some(version_id) = selected {
        return render_install_confirm(&version_id, cx).into_any_element();
    }

    let tokens = SilexTheme::tokens(cx);
    let installed_ids: HashSet<String> = cx
        .global::<AppState>()
        .versions
        .read(cx)
        .instances
        .iter()
        .map(|i| i.id.clone())
        .collect();

    let dl = cx.global::<AppState>().downloads.read(cx);
    let loading = dl.manifest_loading;
    let last_error = dl.last_error.clone();
    let filter_tab = dl.filter_tab;
    let latest_pair = dl
        .manifest
        .as_ref()
        .map(|m| (m.latest.release.clone(), m.latest.snapshot.clone()));
    let entries: Vec<VersionEntry> = dl
        .filtered_manifest_entries()
        .into_iter()
        .cloned()
        .collect();

    let tabs = SubTabBar::new(vec![
        SubTabItem::new("dl-tab-rel", t!("downloads.releases").to_string())
            .active(filter_tab == ManifestFilterTab::Release)
            .on_click(|_, _, cx| {
                let dl = cx.global::<AppState>().downloads.clone();
                dl.update(cx, |s, cx| {
                    s.set_filter_tab(ManifestFilterTab::Release, cx);
                });
            }),
        SubTabItem::new("dl-tab-snap", t!("downloads.snapshots").to_string())
            .active(filter_tab == ManifestFilterTab::Snapshot)
            .on_click(|_, _, cx| {
                let dl = cx.global::<AppState>().downloads.clone();
                dl.update(cx, |s, cx| {
                    s.set_filter_tab(ManifestFilterTab::Snapshot, cx);
                });
            }),
        SubTabItem::new("dl-tab-old", t!("downloads.old_versions").to_string())
            .active(filter_tab == ManifestFilterTab::Old)
            .on_click(|_, _, cx| {
                let dl = cx.global::<AppState>().downloads.clone();
                dl.update(cx, |s, cx| s.set_filter_tab(ManifestFilterTab::Old, cx));
            }),
    ]);

    div()
        .id("dl-minecraft-scroll")
        .flex_1()
        .min_h_0()
        .w_full()
        .overflow_y_scroll()
        .p(px(LayoutTokens::PAGE_PADDING))
        .flex()
        .flex_col()
        .gap(px(16.0))
        .child(
            div()
                .flex()
                .flex_row()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap(px(10.0))
                .child(tabs)
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(8.0))
                        .child(div().w(px(210.0)).child(Input::new(&page.search_input)))
                        .child(
                            Button::new("dl-refresh-manifest")
                                .label(if loading {
                                    t!("common.loading").to_string()
                                } else {
                                    t!("common.refresh").to_string()
                                })
                                .on_click(|_, _, cx| download_actions::fetch_manifest(cx)),
                        ),
                ),
        )
        .when_some(last_error, |col, err| {
            col.child(InlineHint::new(Tone::Danger, err))
        })
        .when_some(latest_pair, |col, (latest_rel, latest_snap)| {
            col.child(render_latest_banner(
                &latest_rel,
                &latest_snap,
                &installed_ids,
                tokens,
            ))
        })
        .child(if entries.is_empty() {
            div()
                .w_full()
                .py(px(40.0))
                .rounded(LayoutTokens::radius_card())
                .bg(tokens.surface_card)
                .border_1()
                .border_color(tokens.border_card)
                .child(EmptyState::new(
                    IconName::Download,
                    if loading {
                        t!("common.loading").to_string()
                    } else {
                        t!("downloads.manifest_empty").to_string()
                    },
                ))
                .into_any_element()
        } else {
            div()
                .w_full()
                .rounded(LayoutTokens::radius_card())
                .bg(tokens.surface_card)
                .border_1()
                .border_color(tokens.border_card)
                .flex()
                .flex_col()
                .children(entries.into_iter().enumerate().map(|(idx, entry)| {
                    let installed = installed_ids.contains(&entry.id);
                    render_version_row(idx, &entry, installed, tokens)
                }))
                .into_any_element()
        })
        .into_any_element()
}

fn render_latest_banner(
    latest_rel: &str,
    latest_snap: &str,
    installed_ids: &HashSet<String>,
    tokens: ThemeTokens,
) -> impl IntoElement {
    let cards = [
        (
            "dl-latest-rel",
            t!("downloads.latest_release").to_string(),
            latest_rel.to_owned(),
            Tone::Success,
        ),
        (
            "dl-latest-snap",
            t!("downloads.latest_snapshot").to_string(),
            latest_snap.to_owned(),
            Tone::Info,
        ),
    ];

    div()
        .flex()
        .flex_row()
        .gap(px(12.0))
        .children(cards.into_iter().map(|(id, label, ver, tone)| {
            let installed = installed_ids.contains(&ver);
            let pick_ver = ver.clone();
            div()
                .id(id)
                .flex_1()
                .p(px(14.0))
                .rounded(LayoutTokens::radius_card())
                .bg(tokens.surface_card)
                .border_1()
                .border_color(tokens.border_card)
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .gap(px(10.0))
                .cursor_pointer()
                .hover(move |s| {
                    s.bg(tokens.surface_card_hover)
                        .border_color(tokens.border_strong)
                })
                .on_click(move |_, _, cx| {
                    let dl = cx.global::<AppState>().downloads.clone();
                    dl.update(cx, |s, cx| s.select_version(Some(pick_ver.clone()), cx));
                })
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(4.0))
                        .child(StatusBadge::new(label).tone(tone))
                        .child(
                            div()
                                .text_size(px(16.0))
                                .font_weight(FontWeight::BOLD)
                                .text_color(tokens.text_strong)
                                .child(ver),
                        ),
                )
                .child(if installed {
                    StatusBadge::new(t!("downloads.installed").to_string())
                        .tone(Tone::Accent)
                        .into_any_element()
                } else {
                    Icon::new(IconName::ChevronRight)
                        .size(px(15.0))
                        .text_color(tokens.text_muted)
                        .into_any_element()
                })
        }))
}

fn render_version_row(
    idx: usize,
    entry: &VersionEntry,
    installed: bool,
    tokens: ThemeTokens,
) -> impl IntoElement + use<> {
    let pick_id = entry.id.clone();
    let date_short = entry
        .release_time
        .get(..10)
        .unwrap_or(&entry.release_time)
        .to_owned();
    let (type_label, tone) = match entry.version_type {
        VersionType::Release => (t!("downloads.releases").to_string(), Tone::Success),
        VersionType::Snapshot => (t!("downloads.snapshots").to_string(), Tone::Info),
        VersionType::OldBeta | VersionType::OldAlpha | VersionType::Unknown => {
            (t!("downloads.old_versions").to_string(), Tone::Neutral)
        }
    };

    div()
        .id(("dl-ver-row", idx))
        .w_full()
        .px(px(16.0))
        .py(px(11.0))
        .border_b_1()
        .border_color(tokens.border_subtle)
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .gap(px(12.0))
        .cursor_pointer()
        .hover(move |s| s.bg(tokens.surface_item_hover))
        .on_click(move |_, _, cx| {
            let dl = cx.global::<AppState>().downloads.clone();
            dl.update(cx, |s, cx| s.select_version(Some(pick_id.clone()), cx));
        })
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(10.0))
                .child(
                    div()
                        .text_size(px(13.5))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(tokens.text_strong)
                        .child(entry.id.clone()),
                )
                .child(StatusBadge::new(type_label).tone(tone)),
        )
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(10.0))
                .child(
                    div()
                        .text_size(px(11.5))
                        .text_color(tokens.text_muted)
                        .child(date_short),
                )
                .child(if installed {
                    StatusBadge::new(t!("downloads.installed").to_string())
                        .tone(Tone::Accent)
                        .into_any_element()
                } else {
                    StatusBadge::new(t!("downloads.install").to_string())
                        .tone(Tone::Neutral)
                        .into_any_element()
                }),
        )
}

fn render_install_confirm(version_id: &str, cx: &mut Context<DownloadsPage>) -> impl IntoElement {
    let tokens = SilexTheme::tokens(cx);
    let ver_for_install = version_id.to_owned();

    div()
        .flex_1()
        .min_h_0()
        .w_full()
        .p(px(LayoutTokens::PAGE_PADDING))
        .flex()
        .flex_col()
        .gap(px(16.0))
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(12.0))
                .child(
                    div()
                        .id("dl-install-back")
                        .size(px(34.0))
                        .rounded(LayoutTokens::radius_sm())
                        .bg(tokens.surface_card)
                        .border_1()
                        .border_color(tokens.border_card)
                        .flex()
                        .items_center()
                        .justify_center()
                        .cursor_pointer()
                        .hover(move |s| s.bg(tokens.surface_card_hover))
                        .on_click(|_, _, cx| {
                            let dl = cx.global::<AppState>().downloads.clone();
                            dl.update(cx, |s, cx| s.select_version(None, cx));
                        })
                        .child(
                            Icon::new(IconName::ArrowLeft)
                                .size(px(15.0))
                                .text_color(tokens.text_primary),
                        ),
                )
                .child(
                    div()
                        .text_size(px(18.0))
                        .font_weight(FontWeight::BOLD)
                        .text_color(tokens.text_strong)
                        .child(format!("Minecraft {version_id}")),
                ),
        )
        .child(
            SectionCard::new()
                .title(t!("downloads.cat_minecraft").to_string())
                .subtitle(version_id.to_owned())
                .child(InlineHint::new(
                    Tone::Info,
                    t!("downloads.vanilla_install_hint").to_string(),
                )),
        )
        .child(
            div().flex().flex_row().justify_center().pt(px(8.0)).child(
                Button::new("dl-start-vanilla-install")
                    .primary()
                    .label(t!("downloads.start_download").to_string())
                    .on_click(move |_, _, cx| {
                        download_actions::start_vanilla_install(cx, ver_for_install.clone());
                    }),
            ),
        )
}

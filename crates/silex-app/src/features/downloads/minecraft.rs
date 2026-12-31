//! Minecraft 原版清单浏览、可折叠手风琴分类与搜索过滤视图。

use std::collections::HashSet;
use std::sync::Arc;

use gpui_kit::assets::IconName;
use gpui_kit::component::Icon;
use gpui_kit::component::button::Button;
use gpui_kit::component::input::Input;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Context, FontWeight, InteractiveElement, IntoElement, ParentElement,
    StatefulInteractiveElement, Styled, Window, div, px,
};
use rust_i18n::t;
use silex_core::minecraft::{VersionEntry, VersionManifest};

use crate::features::downloads::actions as download_actions;
use crate::features::downloads::install_confirm::render_install_confirm;
use crate::features::downloads::manifest_groups::{
    ManifestGroup, classify_version, partition_versions, render_version_row,
};
use crate::features::downloads::{DownloadsPage, ManifestAccordions};
use crate::ui::theme::{LayoutTokens, SilexTheme, ThemeTokens};
use crate::ui::widgets::motion::accordion_progress;
use crate::ui::widgets::{EmptyState, InlineHint, PixelBlockKind, Tone};

const MAX_GROUP_ROWS: usize = 80;

/// 渲染 Minecraft 原版下载主区域（最新版本卡 + 手风琴分类或搜索结果，或单版本安装确认视图）。
pub(crate) fn render_minecraft_view(
    page: &DownloadsPage,
    window: &mut Window,
    cx: &mut Context<DownloadsPage>,
) -> impl IntoElement {
    let selected = crate::features::downloads::DownloadStoreGlobal::entity(cx)
        .read(cx)
        .selected_version_id
        .clone();
    if let Some(version_id) = selected {
        return render_install_confirm(page, &version_id, window, cx).into_any_element();
    }

    let tokens = SilexTheme::tokens(cx);
    let installed_ids: HashSet<String> =
        crate::features::instances::InstanceStoreGlobal::entity(cx)
            .read(cx)
            .instances
            .iter()
            .map(|i| i.manifest.mc_version.clone())
            .collect();
    let (loading, last_error, search_kw, manifest) = {
        let dl_entity = crate::features::downloads::DownloadStoreGlobal::entity(cx);
        let dl = dl_entity.read(cx);
        (
            dl.manifest_loading,
            dl.last_error.clone(),
            dl.search_query.trim().to_ascii_lowercase(),
            dl.manifest.as_ref().map(Arc::clone),
        )
    };

    let body = match manifest.as_deref() {
        None => render_empty_manifest(loading, tokens).into_any_element(),
        Some(m) if !search_kw.is_empty() => {
            let matched: Vec<&VersionEntry> = m
                .versions
                .iter()
                .filter(|e| e.id.to_ascii_lowercase().contains(&search_kw))
                .take(MAX_GROUP_ROWS)
                .collect();
            render_search_results(&matched, &installed_ids, loading, tokens).into_any_element()
        }
        Some(m) => {
            render_accordions_body(page, m, &installed_ids, tokens, window, cx).into_any_element()
        }
    };

    div()
        .id("dl-minecraft-scroll")
        .flex_1()
        .min_h_0()
        .w_full()
        .p(px(LayoutTokens::PAGE_PADDING))
        .flex()
        .flex_col()
        .gap(px(14.0))
        .child(render_toolbar(page, loading, tokens))
        .when_some(last_error, |col, err| {
            col.child(InlineHint::new(Tone::Danger, err))
        })
        .child(body)
        .overflow_y_scrollbar()
        .id("dl-minecraft-scrollbar")
        .into_any_element()
}

fn card_shell(tokens: ThemeTokens) -> gpui_kit::Div {
    div()
        .w_full()
        .rounded(LayoutTokens::radius_card())
        .bg(tokens.surface_card)
        .border_1()
        .border_color(tokens.border_card)
        .shadow(tokens.shadow_card())
        .overflow_hidden()
        .flex()
        .flex_col()
}

fn render_accordions_body(
    page: &DownloadsPage,
    manifest: &VersionManifest,
    installed_ids: &HashSet<String>,
    tokens: ThemeTokens,
    window: &mut Window,
    cx: &mut Context<DownloadsPage>,
) -> impl IntoElement {
    let latest_entry = manifest
        .versions
        .iter()
        .find(|v| v.id == manifest.latest.release)
        .or_else(|| manifest.versions.first());
    let (releases, snapshots, olds, april_fools) = partition_versions(&manifest.versions);
    let accordions = page.minecraft.accordions;
    let groups = [
        (
            ManifestGroup::Release,
            releases,
            accordions.is_release_open(),
        ),
        (
            ManifestGroup::Snapshot,
            snapshots,
            accordions.is_snapshot_open(),
        ),
        (ManifestGroup::Old, olds, accordions.is_old_open()),
        (
            ManifestGroup::AprilFools,
            april_fools,
            accordions.is_april_fools_open(),
        ),
    ];

    let mut col = div()
        .flex()
        .flex_col()
        .gap(px(12.0))
        .when_some(latest_entry, |col, entry| {
            col.child(render_latest_card(entry, installed_ids, tokens))
        });
    for (group, entries, open) in groups {
        col = col.child(render_accordion_card(
            AccordionCardProps {
                group,
                entries: &entries,
                open,
                installed_ids,
                tokens,
            },
            window,
            cx,
        ));
    }
    col
}

fn render_toolbar(page: &DownloadsPage, loading: bool, tokens: ThemeTokens) -> impl IntoElement {
    let label = if loading {
        t!("common.loading")
    } else {
        t!("common.refresh")
    };
    div()
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .gap(px(10.0))
        .child(
            div().flex_1().max_w(px(320.0)).child(
                Input::new(&page.inputs.search).prefix(
                    Icon::new(IconName::Search)
                        .size(px(14.0))
                        .text_color(tokens.text_muted),
                ),
            ),
        )
        .child(
            Button::new("dl-refresh-manifest")
                .icon(IconName::RefreshCw)
                .label(label.to_string())
                .on_click(|_, _, cx| download_actions::refresh_manifest(cx)),
        )
}

fn render_latest_card(
    entry: &VersionEntry,
    installed_ids: &HashSet<String>,
    tokens: ThemeTokens,
) -> impl IntoElement {
    let installed = installed_ids.contains(&entry.id);
    card_shell(tokens)
        .child(
            div()
                .px(px(16.0))
                .pt(px(12.0))
                .pb(px(4.0))
                .text_size(px(12.0))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(tokens.text_muted)
                .child(t!("downloads.latest").to_string()),
        )
        .child(render_version_row(
            super::manifest_groups::VersionRowProps {
                row_id: ("dl-latest-row", 0),
                entry,
                block_kind: PixelBlockKind::Grass,
                installed,
                is_first: false,
                is_last: true,
            },
            tokens,
        ))
}

#[derive(Clone, Copy)]
struct AccordionCardProps<'a> {
    group: ManifestGroup,
    entries: &'a [&'a VersionEntry],
    open: bool,
    installed_ids: &'a HashSet<String>,
    tokens: ThemeTokens,
}

fn render_accordion_card(
    props: AccordionCardProps<'_>,
    window: &mut Window,
    cx: &mut Context<DownloadsPage>,
) -> impl IntoElement {
    let AccordionCardProps {
        group,
        entries,
        open,
        installed_ids,
        tokens,
    } = props;
    let (prefix, title_base, kind) = group.meta();
    let title = format!("{title_base} ({})", entries.len());
    let has_entries = !entries.is_empty();
    let anim_id = format!("{prefix}-anim");
    let expand_progress = accordion_progress(anim_id, open && has_entries, window, cx);
    let show_body = (open || expand_progress > 0.01) && has_entries;
    let chevron = if open {
        IconName::ChevronUp
    } else {
        IconName::ChevronRight
    };
    let max_body_h = (entries.len().min(MAX_GROUP_ROWS) as f32 * 56.0).min(2400.0);

    let card_group: &'static str = match group {
        ManifestGroup::Release => "dl-acc-release-group",
        ManifestGroup::Snapshot => "dl-acc-snapshot-group",
        ManifestGroup::Old => "dl-acc-old-group",
        ManifestGroup::AprilFools => "dl-acc-april-fools-group",
    };

    card_shell(tokens)
        .group(card_group)
        .hover(move |s| s.border_color(tokens.accent.opacity(0.50)))
        .when(open, |el| el.border_color(tokens.accent.opacity(0.40)))
        .child(
            div()
                .id(prefix)
                .w_full()
                .px(px(18.0))
                .py(px(14.0))
                .when(show_body, |el| el.rounded_t(LayoutTokens::radius_card()))
                .when(!show_body, |el| el.rounded(LayoutTokens::radius_card()))
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .cursor_pointer()
                .hover(move |s| s.bg(tokens.accent_soft.opacity(0.32)))
                .on_click(cx.listener(move |this, _, _, cx| {
                    let bit = match group {
                        ManifestGroup::Release => ManifestAccordions::bit_for(0),
                        ManifestGroup::Snapshot => ManifestAccordions::bit_for(1),
                        ManifestGroup::Old => ManifestAccordions::bit_for(2),
                        ManifestGroup::AprilFools => ManifestAccordions::bit_for(3),
                    };
                    this.minecraft.accordions.toggle_bit(bit);
                    cx.notify();
                }))
                .child(
                    div()
                        .text_size(px(14.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(if open {
                            tokens.accent
                        } else {
                            tokens.text_strong
                        })
                        .group_hover(card_group, move |s| s.text_color(tokens.accent))
                        .child(title),
                )
                .child(
                    div()
                        .text_color(if open {
                            tokens.accent
                        } else {
                            tokens.text_muted
                        })
                        .group_hover(card_group, move |s| s.text_color(tokens.accent))
                        .child(Icon::new(chevron).size(px(15.0))),
                ),
        )
        .when(show_body, |card| {
            card.child(
                div()
                    .w_full()
                    .max_h(px(max_body_h * expand_progress))
                    .overflow_hidden()
                    .opacity(expand_progress)
                    .flex()
                    .flex_col()
                    .children({
                        let visible_count = entries.len().min(MAX_GROUP_ROWS);
                        entries
                            .iter()
                            .copied()
                            .take(MAX_GROUP_ROWS)
                            .enumerate()
                            .map(move |(idx, entry)| {
                                let installed = installed_ids.contains(&entry.id);
                                let is_last = idx + 1 == visible_count;
                                render_version_row(
                                    super::manifest_groups::VersionRowProps {
                                        row_id: (prefix, idx),
                                        entry,
                                        block_kind: kind,
                                        installed,
                                        is_first: false,
                                        is_last,
                                    },
                                    tokens,
                                )
                            })
                    }),
            )
        })
}

fn render_search_results(
    entries: &[&VersionEntry],
    installed_ids: &HashSet<String>,
    loading: bool,
    tokens: ThemeTokens,
) -> impl IntoElement {
    if entries.is_empty() {
        return render_empty_manifest(loading, tokens).into_any_element();
    }
    let total = entries.len();
    card_shell(tokens)
        .children(entries.iter().copied().enumerate().map(|(idx, entry)| {
            let installed = installed_ids.contains(&entry.id);
            let (_, _, kind) = classify_version(entry).meta();
            render_version_row(
                super::manifest_groups::VersionRowProps {
                    row_id: ("dl-search-row", idx),
                    entry,
                    block_kind: kind,
                    installed,
                    is_first: idx == 0,
                    is_last: idx + 1 == total,
                },
                tokens,
            )
        }))
        .into_any_element()
}

fn render_empty_manifest(loading: bool, tokens: ThemeTokens) -> impl IntoElement {
    let msg = if loading {
        t!("common.loading")
    } else {
        t!("downloads.manifest_empty")
    };
    card_shell(tokens)
        .py(px(40.0))
        .child(EmptyState::new(IconName::Download, msg.to_string()))
}

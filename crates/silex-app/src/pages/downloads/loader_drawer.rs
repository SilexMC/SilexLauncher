//! 四大 Mod Loader 展开抽屉视图（PCL CE 无缝列表风 + `assets/` 图标 + 稳定/测试分组 + 滚动条）。

use gpui_kit::assets::IconName;
use gpui_kit::component::Icon;
use gpui_kit::component::button::Button;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Context, FontWeight, InteractiveElement, IntoElement, ParentElement,
    StatefulInteractiveElement, Styled, Window, div, img, px,
};
use rust_i18n::t;
use silex_core::instance::LoaderKind;
use silex_core::loader::LoaderVersionSummary;

use crate::assets::{
    LOADER_FABRIC_PATH, LOADER_FORGE_PATH, LOADER_NEOFORGE_PATH, LOADER_OPTIFINE_PATH,
};
use crate::components::motion::cascade_row_entrance;
use crate::pages::downloads::DownloadsPage;
use crate::state::AppState;
use crate::state::downloads::loader::LoaderListSlot;
use crate::state::downloads::loader_actions;
use crate::theme::{LayoutTokens, ThemeTokens};

const MAX_VISIBLE_LOADER_VERSIONS: usize = 60;

/// 渲染展开后的 Loader 版本选择抽屉主体（含右侧可视化滚动条）。
#[allow(clippy::too_many_arguments)]
pub(super) fn render_drawer_body(
    version_id: &str,
    kind: LoaderKind,
    slot: &LoaderListSlot,
    selected: Option<&str>,
    is_expanded: bool,
    tokens: ThemeTokens,
    window: &mut Window,
    cx: &mut Context<DownloadsPage>,
) -> impl IntoElement + use<> {
    match slot {
        LoaderListSlot::Idle | LoaderListSlot::Loading => div()
            .px(px(12.0))
            .py(px(14.0))
            .text_size(px(13.0))
            .text_color(tokens.text_muted)
            .child(t!("common.loading").to_string())
            .into_any_element(),
        LoaderListSlot::Error(err) => {
            let retry_mc = version_id.to_owned();
            div()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .gap(px(12.0))
                .px(px(10.0))
                .py(px(8.0))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_size(px(12.5))
                        .text_color(tokens.status_danger)
                        .child(err.clone()),
                )
                .child(
                    Button::new(loader_retry_id(kind))
                        .label(t!("common.retry").to_string())
                        .on_click(move |_, _, cx| {
                            loader_actions::fetch_loader_versions(cx, retry_mc.clone(), kind);
                        }),
                )
                .into_any_element()
        }
        LoaderListSlot::Loaded(list) if list.is_empty() => div()
            .px(px(12.0))
            .py(px(14.0))
            .text_size(px(13.0))
            .text_color(tokens.text_muted)
            .child(t!("downloads.loader_empty").to_string())
            .into_any_element(),
        LoaderListSlot::Loaded(list) => {
            let reveal_key = (kind, list.len(), is_expanded);
            let mut scroll_col = div()
                .id(loader_scroll_id(kind))
                .w_full()
                .max_h(px(312.0))
                .pr(px(10.0))
                .flex()
                .flex_col()
                .gap(px(2.0));

            let visible: Vec<&LoaderVersionSummary> =
                list.iter().take(MAX_VISIBLE_LOADER_VERSIONS).collect();
            let stable: Vec<(usize, &LoaderVersionSummary)> = visible
                .iter()
                .enumerate()
                .filter(|(_, item)| !item.is_prerelease)
                .map(|(idx, item)| (idx, *item))
                .collect();
            let prerelease: Vec<(usize, &LoaderVersionSummary)> = visible
                .iter()
                .enumerate()
                .filter(|(_, item)| item.is_prerelease)
                .map(|(idx, item)| (idx, *item))
                .collect();

            let has_both_channels = !stable.is_empty() && !prerelease.is_empty();
            let featured = if list.len() > 1 {
                list.iter()
                    .find(|item| item.recommended)
                    .or_else(|| stable.first().map(|(_, item)| *item))
                    .or_else(|| list.first())
            } else {
                None
            };

            let mut anim_idx = 0usize;
            if let Some(top_item) = featured {
                let (opacity, offset) = cascade_row_entrance(
                    loader_row_prefix(kind),
                    reveal_key,
                    anim_idx,
                    24,
                    10.0,
                    window,
                    cx,
                );
                anim_idx += 1;
                scroll_col =
                    scroll_col.child(div().opacity(opacity).mt(offset).child(render_version_item(
                        kind,
                        usize::MAX,
                        top_item,
                        format_featured_subtitle(top_item),
                        selected == Some(top_item.version.as_str()),
                        34.0,
                        tokens,
                    )));
            }

            let mut append = |col, items: &[(usize, &LoaderVersionSummary)]| {
                append_version_group(
                    col,
                    kind,
                    reveal_key,
                    &mut anim_idx,
                    items,
                    selected,
                    tokens,
                    window,
                    cx,
                )
            };

            if has_both_channels {
                scroll_col = scroll_col.child(render_section_header(
                    t!("downloads.loader_stable_group", count = stable.len()).to_string(),
                    tokens,
                ));
                scroll_col = append(scroll_col, &stable);
                scroll_col = scroll_col.child(render_section_header(
                    t!(
                        "downloads.loader_prerelease_group",
                        count = prerelease.len()
                    )
                    .to_string(),
                    tokens,
                ));
                scroll_col = append(scroll_col, &prerelease);
            } else {
                if featured.is_some() {
                    scroll_col = scroll_col.child(render_section_header(
                        t!("downloads.loader_all_versions", count = list.len()).to_string(),
                        tokens,
                    ));
                }
                let indexed: Vec<(usize, &LoaderVersionSummary)> =
                    visible.into_iter().enumerate().collect();
                scroll_col = append(scroll_col, &indexed);
            }

            scroll_col
                .overflow_y_scrollbar()
                .id(loader_scrollbar_id(kind))
                .into_any_element()
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn append_version_group(
    mut col: gpui_kit::Stateful<gpui_kit::Div>,
    kind: LoaderKind,
    reveal_key: (LoaderKind, usize, bool),
    anim_idx: &mut usize,
    items: &[(usize, &LoaderVersionSummary)],
    selected: Option<&str>,
    tokens: ThemeTokens,
    window: &mut Window,
    cx: &mut Context<DownloadsPage>,
) -> gpui_kit::Stateful<gpui_kit::Div> {
    for &(orig_idx, item) in items {
        let (opacity, offset) = cascade_row_entrance(
            loader_row_prefix(kind),
            reveal_key,
            *anim_idx,
            22,
            8.0,
            window,
            cx,
        );
        *anim_idx += 1;
        col = col.child(div().opacity(opacity).mt(offset).child(render_version_item(
            kind,
            orig_idx,
            item,
            format_version_subtitle(item),
            selected == Some(item.version.as_str()),
            30.0,
            tokens,
        )));
    }
    col
}

fn render_section_header(label: String, tokens: ThemeTokens) -> impl IntoElement + use<> {
    div()
        .px(px(12.0))
        .pt(px(12.0))
        .pb(px(4.0))
        .text_size(px(12.5))
        .font_weight(FontWeight::MEDIUM)
        .text_color(tokens.text_muted)
        .child(label)
}

fn format_version_subtitle(item: &LoaderVersionSummary) -> String {
    if item.is_prerelease {
        t!("downloads.loader_prerelease").to_string()
    } else {
        t!("downloads.loader_stable").to_string()
    }
}

fn format_featured_subtitle(item: &LoaderVersionSummary) -> String {
    let lead = if item.recommended {
        t!("downloads.loader_recommended").to_string()
    } else {
        t!("downloads.loader_latest").to_string()
    };
    let kind_label = format_version_subtitle(item);
    format!("{lead} | {kind_label}")
}

fn render_version_item(
    kind: LoaderKind,
    idx: usize,
    item: &LoaderVersionSummary,
    subtitle: String,
    is_selected: bool,
    icon_size: f32,
    tokens: ThemeTokens,
) -> impl IntoElement + use<> {
    let ver = item.version.clone();

    div()
        .id((loader_scroll_id(kind), idx))
        .w_full()
        .px(px(12.0))
        .py(px(8.0))
        .rounded(LayoutTokens::radius_sm())
        .bg(if is_selected {
            tokens.accent_soft
        } else {
            gpui_kit::transparent_black()
        })
        .border_1()
        .border_color(if is_selected {
            tokens.accent.opacity(0.45)
        } else {
            gpui_kit::transparent_black()
        })
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .gap(px(12.0))
        .cursor_pointer()
        .hover(move |s| {
            s.bg(tokens.surface_item_hover)
                .border_color(tokens.border_subtle)
        })
        .on_click(move |_, _, cx| {
            let dl = cx.global::<AppState>().downloads.clone();
            dl.update(cx, |s, cx| {
                s.loader_selection.select_loader(kind, ver.clone());
                s.expanded_loader = None;
                cx.notify();
            });
        })
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(12.0))
                .min_w_0()
                .child(
                    img(loader_icon_path(kind))
                        .size(px(icon_size))
                        .flex_shrink_0(),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(2.0))
                        .min_w_0()
                        .child(
                            div()
                                .text_size(px(14.0))
                                .font_weight(if is_selected {
                                    FontWeight::SEMIBOLD
                                } else {
                                    FontWeight::MEDIUM
                                })
                                .text_color(if is_selected {
                                    tokens.accent
                                } else {
                                    tokens.text_strong
                                })
                                .child(item.version.clone()),
                        )
                        .child(
                            div()
                                .text_size(px(12.0))
                                .text_color(tokens.text_muted)
                                .child(subtitle),
                        ),
                ),
        )
        .when(is_selected, |row| {
            row.child(
                Icon::new(IconName::Check)
                    .size(px(15.0))
                    .text_color(tokens.accent),
            )
        })
}

const fn loader_icon_path(kind: LoaderKind) -> &'static str {
    match kind {
        LoaderKind::Fabric => LOADER_FABRIC_PATH,
        LoaderKind::NeoForge => LOADER_NEOFORGE_PATH,
        LoaderKind::Forge | LoaderKind::Vanilla => LOADER_FORGE_PATH,
        LoaderKind::OptiFine => LOADER_OPTIFINE_PATH,
    }
}

const fn loader_retry_id(kind: LoaderKind) -> &'static str {
    match kind {
        LoaderKind::Forge => "dl-loader-retry-forge",
        LoaderKind::NeoForge => "dl-loader-retry-neoforge",
        LoaderKind::Fabric => "dl-loader-retry-fabric",
        LoaderKind::OptiFine => "dl-loader-retry-optifine",
        LoaderKind::Vanilla => "dl-loader-retry-vanilla",
    }
}

const fn loader_scroll_id(kind: LoaderKind) -> &'static str {
    match kind {
        LoaderKind::Forge => "dl-loader-list-forge",
        LoaderKind::NeoForge => "dl-loader-list-neoforge",
        LoaderKind::Fabric => "dl-loader-list-fabric",
        LoaderKind::OptiFine => "dl-loader-list-optifine",
        LoaderKind::Vanilla => "dl-loader-list-vanilla",
    }
}

const fn loader_scrollbar_id(kind: LoaderKind) -> &'static str {
    match kind {
        LoaderKind::Forge => "dl-loader-scrollbar-forge",
        LoaderKind::NeoForge => "dl-loader-scrollbar-neoforge",
        LoaderKind::Fabric => "dl-loader-scrollbar-fabric",
        LoaderKind::OptiFine => "dl-loader-scrollbar-optifine",
        LoaderKind::Vanilla => "dl-loader-scrollbar-vanilla",
    }
}

const fn loader_row_prefix(kind: LoaderKind) -> &'static str {
    match kind {
        LoaderKind::Forge => "dl-loader-row-forge",
        LoaderKind::NeoForge => "dl-loader-row-neoforge",
        LoaderKind::Fabric => "dl-loader-row-fabric",
        LoaderKind::OptiFine => "dl-loader-row-optifine",
        LoaderKind::Vanilla => "dl-loader-row-vanilla",
    }
}

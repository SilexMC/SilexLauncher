//! 四大 Mod Loader 展开抽屉视图（PCL CE 无缝列表风 + 像素图标 + 错峰瀑布流入场）。

use gpui_kit::assets::IconName;
use gpui_kit::component::Icon;
use gpui_kit::component::button::Button;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Context, FontWeight, InteractiveElement, IntoElement, ParentElement,
    StatefulInteractiveElement, Styled, Window, div, px,
};
use rust_i18n::t;
use silex_core::instance::LoaderKind;
use silex_core::loader::LoaderVersionSummary;

use crate::components::motion::cascade_row_entrance;
use crate::pages::downloads::DownloadsPage;
use crate::pages::downloads::loader_icons::render_loader_icon;
use crate::state::AppState;
use crate::state::downloads::loader::LoaderListSlot;
use crate::state::downloads::loader_actions;
use crate::theme::{LayoutTokens, ThemeTokens};

const MAX_VISIBLE_LOADER_VERSIONS: usize = 60;

/// 渲染展开后的 Loader 版本选择抽屉主体。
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
            let show_featured = kind != LoaderKind::Fabric && list.len() > 1;
            let featured = if show_featured {
                list.iter()
                    .find(|item| item.recommended)
                    .or_else(|| list.first())
            } else {
                None
            };
            let mut scroll_col = div()
                .id(loader_scroll_id(kind))
                .w_full()
                .max_h(px(312.0))
                .overflow_y_scroll()
                .flex()
                .flex_col()
                .gap(px(2.0));

            if let Some(top_item) = featured {
                let (opacity, offset) = cascade_row_entrance(
                    loader_row_prefix(kind),
                    reveal_key,
                    0,
                    26,
                    10.0,
                    window,
                    cx,
                );
                let subtitle = format_featured_subtitle(top_item);
                scroll_col = scroll_col
                    .child(div().opacity(opacity).mt(offset).child(render_version_item(
                        kind,
                        usize::MAX,
                        top_item,
                        subtitle,
                        selected == Some(top_item.version.as_str()),
                        34.0,
                        tokens,
                    )))
                    .child(
                        div()
                            .px(px(12.0))
                            .pt(px(12.0))
                            .pb(px(4.0))
                            .text_size(px(12.5))
                            .text_color(tokens.text_muted)
                            .child(
                                t!("downloads.loader_all_versions", count = list.len()).to_string(),
                            ),
                    );
            }

            let offset_idx = usize::from(featured.is_some());
            for (idx, item) in list.iter().take(MAX_VISIBLE_LOADER_VERSIONS).enumerate() {
                let (opacity, offset) = cascade_row_entrance(
                    loader_row_prefix(kind),
                    reveal_key,
                    idx + offset_idx,
                    24,
                    8.0,
                    window,
                    cx,
                );
                let subtitle = format_version_subtitle(item);
                scroll_col =
                    scroll_col.child(div().opacity(opacity).mt(offset).child(render_version_item(
                        kind,
                        idx,
                        item,
                        subtitle,
                        selected == Some(item.version.as_str()),
                        30.0,
                        tokens,
                    )));
            }

            scroll_col.into_any_element()
        }
    }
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
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .gap(px(12.0))
        .cursor_pointer()
        .hover(move |s| s.bg(tokens.surface_item_hover))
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
                .child(render_loader_icon(kind, icon_size))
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

const fn loader_row_prefix(kind: LoaderKind) -> &'static str {
    match kind {
        LoaderKind::Forge => "dl-loader-row-forge",
        LoaderKind::NeoForge => "dl-loader-row-neoforge",
        LoaderKind::Fabric => "dl-loader-row-fabric",
        LoaderKind::OptiFine => "dl-loader-row-optifine",
        LoaderKind::Vanilla => "dl-loader-row-vanilla",
    }
}

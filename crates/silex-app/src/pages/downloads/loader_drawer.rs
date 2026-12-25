//! 四大 Mod Loader 展开抽屉视图（加载中、错误重试、空态与可滚动版本列表）。

use gpui_kit::component::button::Button;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    FontWeight, InteractiveElement, IntoElement, ParentElement, StatefulInteractiveElement, Styled,
    div, px,
};
use rust_i18n::t;
use silex_core::instance::LoaderKind;
use silex_core::loader::LoaderVersionSummary;

use crate::components::{StatusBadge, Tone};
use crate::state::AppState;
use crate::state::downloads::loader::LoaderListSlot;
use crate::state::downloads::loader_actions;
use crate::theme::{LayoutTokens, ThemeTokens};

const MAX_VISIBLE_LOADER_VERSIONS: usize = 60;

/// 渲染展开后的 Loader 版本选择抽屉主体。
pub(super) fn render_drawer_body(
    version_id: &str,
    kind: LoaderKind,
    slot: &LoaderListSlot,
    selected: Option<&str>,
    tokens: ThemeTokens,
) -> impl IntoElement + use<> {
    match slot {
        LoaderListSlot::Idle | LoaderListSlot::Loading => div()
            .py(px(10.0))
            .text_size(px(12.5))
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
                .py(px(6.0))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_size(px(12.0))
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
            .py(px(10.0))
            .text_size(px(12.5))
            .text_color(tokens.text_muted)
            .child(t!("downloads.loader_empty").to_string())
            .into_any_element(),
        LoaderListSlot::Loaded(list) => div()
            .id(loader_scroll_id(kind))
            .w_full()
            .max_h(px(220.0))
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap(px(4.0))
            .children(
                list.iter()
                    .take(MAX_VISIBLE_LOADER_VERSIONS)
                    .enumerate()
                    .map(|(idx, item)| {
                        render_version_item(
                            kind,
                            idx,
                            item,
                            selected == Some(item.version.as_str()),
                            tokens,
                        )
                    }),
            )
            .into_any_element(),
    }
}

fn render_version_item(
    kind: LoaderKind,
    idx: usize,
    item: &LoaderVersionSummary,
    is_selected: bool,
    tokens: ThemeTokens,
) -> impl IntoElement + use<> {
    let ver = item.version.clone();
    let detail = item.detail.clone();
    let recommended = item.recommended;
    let prerelease = item.is_prerelease;

    div()
        .id((loader_scroll_id(kind), idx))
        .w_full()
        .px(px(12.0))
        .py(px(8.0))
        .rounded(LayoutTokens::radius_sm())
        .bg(if is_selected {
            tokens.accent_soft
        } else {
            tokens.surface_card
        })
        .border_1()
        .border_color(if is_selected {
            tokens.accent
        } else {
            tokens.border_subtle
        })
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .gap(px(10.0))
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
                .gap(px(8.0))
                .child(
                    div()
                        .text_size(px(13.0))
                        .font_weight(if is_selected {
                            FontWeight::BOLD
                        } else {
                            FontWeight::MEDIUM
                        })
                        .text_color(tokens.text_strong)
                        .child(item.version.clone()),
                )
                .when(recommended, |row| {
                    row.child(
                        StatusBadge::new(t!("downloads.loader_recommended").to_string())
                            .tone(Tone::Success),
                    )
                })
                .when(prerelease, |row| {
                    row.child(
                        StatusBadge::new(t!("downloads.loader_prerelease").to_string())
                            .tone(Tone::Warning),
                    )
                }),
        )
        .when_some(detail, |row, text| {
            row.child(
                div()
                    .text_size(px(11.5))
                    .text_color(tokens.text_muted)
                    .child(text),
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

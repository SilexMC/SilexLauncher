//! 实例详情页「内容」标签视图（模组 / 资源包 / 光影包管理）。

use std::path::PathBuf;

use gpui_kit::assets::IconName;
use gpui_kit::component::Icon;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::switch::Switch;
use gpui_kit::{
    Context, FontWeight, InteractiveElement, IntoElement, ParentElement,
    StatefulInteractiveElement, Styled, div, px,
};
use rust_i18n::t;
use silex_core::instance::InstanceSummary;

use crate::components::{EmptyState, StatusBadge, Tone};
use crate::pages::versions::VersionsPage;
use crate::state::versions::{InstanceContentFilter, InstanceContentItem, actions};
use crate::state::{AppState, DownloadCategory, NavRoute};
use crate::theme::{LayoutTokens, SilexTheme, ThemeTokens};

/// 渲染「内容」标签（模组 / 资源包 / 光影包筛选、启用开关与移除）。
pub(crate) fn render_content_tab(
    inst: &InstanceSummary,
    cx: &mut Context<VersionsPage>,
) -> impl IntoElement {
    let tokens = SilexTheme::tokens(cx);
    let versions = cx.global::<AppState>().versions.read(cx);
    let filter = versions.content_filter;
    let items: Vec<InstanceContentItem> = versions
        .detail_contents
        .iter()
        .filter(|item| filter == InstanceContentFilter::All || item.kind == filter)
        .cloned()
        .collect();

    div()
        .flex()
        .flex_col()
        .gap(px(12.0))
        .child(render_content_toolbar(
            filter,
            inst.game_dir.clone(),
            tokens,
        ))
        .child(if items.is_empty() {
            div()
                .w_full()
                .py(px(36.0))
                .rounded(LayoutTokens::radius_card())
                .bg(tokens.surface_card)
                .border_1()
                .border_color(tokens.border_card)
                .child(EmptyState::new(
                    IconName::Box,
                    t!("versions.content_empty").to_string(),
                ))
                .into_any_element()
        } else {
            let game_dir = inst.game_dir.clone();
            div()
                .w_full()
                .rounded(LayoutTokens::radius_card())
                .bg(tokens.surface_card)
                .border_1()
                .border_color(tokens.border_card)
                .flex()
                .flex_col()
                .children(
                    items
                        .into_iter()
                        .enumerate()
                        .map(|(idx, item)| render_content_row(idx, item, game_dir.clone(), tokens)),
                )
                .into_any_element()
        })
}

fn render_content_toolbar(
    filter: InstanceContentFilter,
    refresh_dir: PathBuf,
    tokens: ThemeTokens,
) -> impl IntoElement {
    let filters = [
        (InstanceContentFilter::All, t!("versions.filter_all")),
        (InstanceContentFilter::Mod, t!("versions.filter_mods")),
        (
            InstanceContentFilter::ResourcePack,
            t!("versions.filter_resourcepacks"),
        ),
        (
            InstanceContentFilter::ShaderPack,
            t!("versions.filter_shaders"),
        ),
    ];

    div()
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .gap(px(10.0))
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(6.0))
                .children(filters.into_iter().enumerate().map(|(idx, (kind, label))| {
                    let active = filter == kind;
                    div()
                        .id(("inst-content-filter", idx))
                        .h(px(30.0))
                        .px(px(12.0))
                        .rounded(LayoutTokens::radius_pill())
                        .bg(if active {
                            tokens.accent_soft
                        } else {
                            tokens.surface_item
                        })
                        .border_1()
                        .border_color(if active {
                            tokens.accent
                        } else {
                            tokens.border_subtle
                        })
                        .flex()
                        .items_center()
                        .text_size(px(12.0))
                        .font_weight(if active {
                            FontWeight::SEMIBOLD
                        } else {
                            FontWeight::MEDIUM
                        })
                        .text_color(if active {
                            tokens.accent
                        } else {
                            tokens.text_secondary
                        })
                        .cursor_pointer()
                        .on_click(move |_, _, cx| {
                            let v = cx.global::<AppState>().versions.clone();
                            v.update(cx, |s, cx| s.set_content_filter(kind, cx));
                        })
                        .child(label.to_string())
                })),
        )
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(8.0))
                .child(
                    Button::new("inst-content-refresh")
                        .icon(IconName::RefreshCw)
                        .label(t!("common.refresh").to_string())
                        .on_click(move |_, _, cx| {
                            actions::refresh_detail_assets(cx, refresh_dir.clone());
                        }),
                )
                .child(
                    Button::new("inst-content-browse")
                        .primary()
                        .icon(IconName::Download)
                        .label(t!("versions.browse_content").to_string())
                        .on_click(|_, _, cx| {
                            let dl = cx.global::<AppState>().downloads.clone();
                            dl.update(cx, |s, cx| {
                                s.set_category(DownloadCategory::Mods, cx);
                            });
                            AppState::set_route(cx, NavRoute::Downloads);
                        }),
                ),
        )
}

fn render_content_row(
    idx: usize,
    item: InstanceContentItem,
    game_dir: PathBuf,
    tokens: ThemeTokens,
) -> impl IntoElement {
    let kind_label = match item.kind {
        InstanceContentFilter::Mod => t!("versions.filter_mods").to_string(),
        InstanceContentFilter::ResourcePack => t!("versions.filter_resourcepacks").to_string(),
        InstanceContentFilter::ShaderPack => t!("versions.filter_shaders").to_string(),
        InstanceContentFilter::All => t!("versions.filter_all").to_string(),
    };
    let toggle_path = item.path.clone();
    let toggle_dir = game_dir.clone();
    let remove_path = item.path.clone();

    div()
        .id(("inst-content-row", idx))
        .w_full()
        .px(px(14.0))
        .py(px(10.0))
        .border_b_1()
        .border_color(tokens.border_subtle)
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .gap(px(12.0))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(10.0))
                .child(StatusBadge::new(kind_label).tone(if item.enabled {
                    Tone::Accent
                } else {
                    Tone::Neutral
                }))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .min_w_0()
                        .child(
                            div()
                                .text_size(px(13.0))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(if item.enabled {
                                    tokens.text_strong
                                } else {
                                    tokens.text_muted
                                })
                                .child(item.display_name),
                        )
                        .child(
                            div()
                                .text_size(px(11.0))
                                .text_color(tokens.text_muted)
                                .child(item.file_name),
                        ),
                ),
        )
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(8.0))
                .child(
                    Switch::new(("inst-content-toggle", idx))
                        .checked(item.enabled)
                        .accessibility_label(if item.enabled {
                            t!("versions.enabled").to_string()
                        } else {
                            t!("versions.disabled").to_string()
                        })
                        .on_change(move |_, _, cx| {
                            actions::toggle_content_enabled(
                                cx,
                                toggle_path.clone(),
                                toggle_dir.clone(),
                            );
                        }),
                )
                .child(
                    div()
                        .id(("inst-content-del", idx))
                        .size(px(30.0))
                        .rounded(LayoutTokens::radius_sm())
                        .bg(tokens.status_danger_bg)
                        .flex()
                        .items_center()
                        .justify_center()
                        .cursor_pointer()
                        .on_click(move |_, _, cx| {
                            actions::remove_content_item(cx, remove_path.clone(), game_dir.clone());
                        })
                        .child(
                            Icon::new(IconName::Delete)
                                .size(px(14.0))
                                .text_color(tokens.status_danger),
                        ),
                ),
        )
}

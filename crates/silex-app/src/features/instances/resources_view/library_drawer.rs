//! 全局 CAS 资源库一键复用抽屉（按当前分类与搜索词筛选并硬链接挂载到本实例）。

use std::collections::HashSet;

use gpui_kit::assets::IconName;
use gpui_kit::component::Disableable as _;
use gpui_kit::component::Icon;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::Input;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Context, FontWeight, InteractiveElement, IntoElement, ParentElement,
    StatefulInteractiveElement, Styled, div, px,
};
use rust_i18n::t;
use silex_content::store::{BlobSearchQuery, IndexedBlob};

use crate::features::community::core::icons::CachedIcon;
use crate::features::community::core::model::format_file_size;
use crate::features::instances::InstancesPage;
use crate::features::instances::resources::actions as res_actions;
use crate::features::instances::resources::helpers::{
    format_authors_summary, reusable_global_blobs, suggest_blob_filename,
};
use crate::features::instances::resources_view::row::{kind_label, render_resource_icon};
use crate::ui::theme::{LayoutTokens, ThemeTokens};
use crate::ui::widgets::{EmptyState, StatusBadge, Tone};

/// 渲染可展开/收起的全局资源库复用抽屉。
pub(super) fn render_library_drawer(
    page: &InstancesPage,
    instance_id: String,
    installed_hashes: HashSet<String>,
    tokens: ThemeTokens,
    cx: &mut Context<InstancesPage>,
) -> impl IntoElement {
    let (loading, filtered) = {
        let res = crate::features::instances::ResourcesStoreGlobal::entity(cx).read(cx);
        let items: Vec<(IndexedBlob, Option<CachedIcon>)> =
            reusable_global_blobs(&res.global_blobs, res.filter, &res.library_search_query)
                .into_iter()
                .map(|blob| {
                    let icon = res.icon_cache.get(&blob.hashes.sha256);
                    (blob.clone(), icon)
                })
                .collect();
        (res.library_loading, items)
    };

    div()
        .w_full()
        .p(px(14.0))
        .rounded(LayoutTokens::radius_card())
        .bg(tokens.surface_card_elevated)
        .border_1()
        .border_color(tokens.border_strong)
        .flex()
        .flex_col()
        .gap(px(10.0))
        .child(render_drawer_header(page, loading, tokens))
        .child(if filtered.is_empty() {
            div()
                .py(px(18.0))
                .child(EmptyState::new(
                    IconName::Database,
                    t!("versions.library_empty").to_string(),
                ))
                .into_any_element()
        } else {
            div()
                .id("inst-library-list")
                .w_full()
                .max_h(px(260.0))
                .flex()
                .flex_col()
                .gap(px(6.0))
                .children(filtered.into_iter().enumerate().map(|(idx, (blob, icon))| {
                    let already = installed_hashes.contains(&blob.hashes.sha256);
                    render_library_row(idx, blob, icon, already, instance_id.clone(), tokens)
                }))
                .overflow_y_scrollbar()
                .id("inst-library-scroll")
                .into_any_element()
        })
}

fn render_drawer_header(
    page: &InstancesPage,
    loading: bool,
    tokens: ThemeTokens,
) -> impl IntoElement {
    div()
        .flex()
        .flex_col()
        .gap(px(8.0))
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .gap(px(10.0))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(2.0))
                        .child(
                            div()
                                .text_size(px(13.5))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(tokens.text_strong)
                                .child(t!("versions.library_title").to_string()),
                        )
                        .child(
                            div()
                                .text_size(px(11.5))
                                .text_color(tokens.text_muted)
                                .child(t!("versions.library_subtitle").to_string()),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(6.0))
                        .child(
                            Button::new("inst-lib-refresh")
                                .icon(IconName::RefreshCw)
                                .label(t!("common.refresh").to_string())
                                .disabled(loading)
                                .on_click(|_, _, cx| {
                                    res_actions::search_global_blobs(
                                        cx,
                                        BlobSearchQuery::default(),
                                    );
                                }),
                        )
                        .child(
                            div()
                                .id("inst-lib-close")
                                .size(px(28.0))
                                .rounded(LayoutTokens::radius_sm())
                                .bg(tokens.surface_item)
                                .border_1()
                                .border_color(tokens.border_subtle)
                                .flex()
                                .items_center()
                                .justify_center()
                                .cursor_pointer()
                                .on_click(|_, _, cx| {
                                    let r =
                                        crate::features::instances::ResourcesStoreGlobal::entity(
                                            cx,
                                        )
                                        .clone();
                                    r.update(cx, |s, cx| s.set_library_drawer(false, cx));
                                })
                                .child(
                                    Icon::new(IconName::Close)
                                        .size(px(14.0))
                                        .text_color(tokens.text_secondary),
                                ),
                        ),
                ),
        )
        .child(
            div()
                .w_full()
                .h(px(32.0))
                .px(px(10.0))
                .rounded(LayoutTokens::radius_sm())
                .bg(tokens.surface_input)
                .border_1()
                .border_color(tokens.border_card)
                .flex()
                .flex_row()
                .items_center()
                .gap(px(8.0))
                .child(
                    Icon::new(IconName::Search)
                        .size(px(13.0))
                        .text_color(tokens.text_muted),
                )
                .child(
                    div().flex_1().min_w_0().child(
                        Input::new(&page.library_search_input)
                            .appearance(false)
                            .bordered(false)
                            .focus_bordered(false),
                    ),
                ),
        )
}

fn render_library_row(
    idx: usize,
    blob: IndexedBlob,
    icon: Option<CachedIcon>,
    installed: bool,
    instance_id: String,
    tokens: ThemeTokens,
) -> impl IntoElement {
    let display_name = if blob.metadata.name.trim().is_empty() {
        blob.hashes.sha256.chars().take(12).collect()
    } else {
        blob.metadata.name.clone()
    };
    let version = blob
        .metadata
        .version
        .clone()
        .filter(|v| !v.trim().is_empty());
    let authors = format_authors_summary(&blob.metadata.authors);
    let size_text = format_file_size(blob.hashes.size);
    let subtitle = match authors {
        Some(a) => format!(
            "{} · {size_text}",
            t!("versions.content_authors", authors = a)
        ),
        None => size_text,
    };
    let suggested = suggest_blob_filename(&blob);
    let sha = blob.hashes.sha256;
    let kind = blob.metadata.kind;
    let toast_name = display_name.clone();

    let mut title_row = div()
        .flex()
        .flex_row()
        .flex_wrap()
        .items_center()
        .gap(px(6.0))
        .child(
            div()
                .text_size(px(12.5))
                .font_weight(FontWeight::MEDIUM)
                .text_color(tokens.text_strong)
                .child(display_name),
        )
        .child(StatusBadge::new(kind_label(kind)).tone(Tone::Accent));
    if let Some(ver) = version {
        title_row = title_row.child(StatusBadge::new(ver).tone(Tone::Neutral));
    }

    div()
        .id(("inst-lib-row", idx))
        .flex_shrink_0()
        .w_full()
        .px(px(10.0))
        .py(px(8.0))
        .rounded(LayoutTokens::radius_sm())
        .bg(tokens.surface_card)
        .border_1()
        .border_color(tokens.border_subtle)
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .gap(px(10.0))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(10.0))
                .child(render_resource_icon(icon, kind, !installed, tokens))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .min_w_0()
                        .gap(px(2.0))
                        .child(title_row)
                        .child(
                            div()
                                .text_size(px(11.0))
                                .text_color(tokens.text_muted)
                                .child(subtitle),
                        ),
                ),
        )
        .child(
            Button::new(("inst-lib-add", idx))
                .when(!installed, |b| b.primary())
                .icon(if installed {
                    IconName::Check
                } else {
                    IconName::Plus
                })
                .label(if installed {
                    t!("versions.library_installed").to_string()
                } else {
                    t!("versions.library_add").to_string()
                })
                .disabled(installed)
                .on_click(move |_, _, cx| {
                    res_actions::install_from_global_blob(
                        cx,
                        instance_id.clone(),
                        sha.clone(),
                        suggested.clone(),
                        toast_name.clone(),
                        kind,
                    );
                }),
        )
}

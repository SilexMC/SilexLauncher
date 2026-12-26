//! 实例详情页「内容」标签视图（自动纳管、筛选、本地导入、全局复用、更新与 GC）。

mod library_drawer;
mod row;
mod toolbar;

use std::collections::HashSet;

use gpui_kit::assets::IconName;
use gpui_kit::component::Disableable as _;
use gpui_kit::component::Icon;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::{Context, FontWeight, IntoElement, ParentElement, Styled, div, px};
use rust_i18n::t;
use silex_content::store::LinkMode;
use silex_core::instance::InstanceRecord;

use crate::components::{EmptyState, InlineHint, Tone};
use crate::pages::versions::VersionsPage;
use crate::state::AppState;
use crate::state::resources::maintenance as res_maintenance;
use crate::theme::{LayoutTokens, SilexTheme, ThemeTokens};

/// 渲染实例详情页「内容」标签。
pub(crate) fn render_content_tab(
    page: &VersionsPage,
    inst: &InstanceRecord,
    cx: &mut Context<VersionsPage>,
) -> impl IntoElement {
    let tokens = SilexTheme::tokens(cx);
    let (
        filter,
        total_count,
        enabled_count,
        linked_count,
        filter_counts,
        filtered_items,
        updates,
        syncing,
        checking_updates,
        updating,
        updating_single_path,
        gc_running,
        library_drawer_open,
        last_error,
        icon_cache,
        installed_hashes,
        has_search,
    ) = {
        let res = cx.global::<AppState>().resources.read(cx);
        let counts = [
            res.items.len(),
            crate::state::count_by_filter(&res.items, crate::state::ResourceFilterKind::Mod),
            crate::state::count_by_filter(
                &res.items,
                crate::state::ResourceFilterKind::ResourcePack,
            ),
            crate::state::count_by_filter(&res.items, crate::state::ResourceFilterKind::ShaderPack),
        ];
        let enabled = res.items.iter().filter(|v| v.reference.enabled).count();
        let linked = res
            .items
            .iter()
            .filter(|v| matches!(v.reference.link_mode, LinkMode::HardLink))
            .count();
        let hashes: HashSet<String> = res
            .items
            .iter()
            .map(|v| v.reference.blob_sha256.clone())
            .collect();
        (
            res.filter,
            res.items.len(),
            enabled,
            linked,
            counts,
            res.filtered_items()
                .into_iter()
                .cloned()
                .collect::<Vec<_>>(),
            res.updates.clone(),
            res.syncing,
            res.checking_updates,
            res.updating,
            res.updating_single_path.clone(),
            res.gc_running,
            res.library_drawer_open,
            res.last_error.clone(),
            res.icon_cache.clone(),
            hashes,
            !res.search_query.trim().is_empty(),
        )
    };
    let inst_id = inst.manifest.id.clone();

    let mut container =
        div()
            .flex()
            .flex_col()
            .gap(px(12.0))
            .child(toolbar::render_content_toolbar(
                page,
                toolbar::ToolbarSnapshot {
                    filter,
                    total_count,
                    enabled_count,
                    linked_count,
                    filter_counts,
                    syncing,
                    checking_updates,
                    updating,
                    gc_running,
                    library_drawer_open,
                    instance_id: inst_id.clone(),
                },
                tokens,
            ));

    if let Some(err) = last_error {
        container = container.child(InlineHint::new(Tone::Danger, err));
    }

    if !updates.is_empty() {
        container = container.child(render_updates_banner(
            updates.len(),
            updating || updating_single_path.is_some(),
            inst_id.clone(),
            tokens,
        ));
    }

    if library_drawer_open {
        container = container.child(library_drawer::render_library_drawer(
            page,
            inst_id.clone(),
            installed_hashes,
            tokens,
            cx,
        ));
    }

    let list_body = if filtered_items.is_empty() {
        let message = if syncing {
            t!("versions.content_syncing").to_string()
        } else if total_count > 0 || has_search {
            t!("versions.content_empty_filtered").to_string()
        } else {
            t!("versions.content_empty").to_string()
        };
        let icon = if syncing {
            IconName::RefreshCw
        } else if total_count > 0 || has_search {
            IconName::Search
        } else {
            IconName::Box
        };
        div()
            .w_full()
            .py(px(36.0))
            .rounded(LayoutTokens::radius_card())
            .bg(tokens.surface_card)
            .border_1()
            .border_color(tokens.border_card)
            .child(EmptyState::new(icon, message))
            .into_any_element()
    } else {
        let any_updating = updating || updating_single_path.is_some();
        div()
            .w_full()
            .rounded(LayoutTokens::radius_card())
            .bg(tokens.surface_card)
            .border_1()
            .border_color(tokens.border_card)
            .overflow_hidden()
            .flex()
            .flex_col()
            .children(filtered_items.into_iter().enumerate().map(|(idx, view)| {
                let candidate = updates
                    .iter()
                    .find(|c| c.reference.relative_path == view.reference.relative_path)
                    .cloned();
                let icon = icon_cache.get(&view.reference.blob_sha256).cloned();
                let is_updating_this =
                    updating_single_path.as_deref() == Some(view.reference.relative_path.as_str());
                row::render_content_row(
                    idx,
                    view,
                    icon,
                    candidate,
                    is_updating_this,
                    any_updating,
                    inst_id.clone(),
                    tokens,
                )
            }))
            .into_any_element()
    };

    container.child(list_body)
}

fn render_updates_banner(
    count: usize,
    busy: bool,
    instance_id: String,
    tokens: ThemeTokens,
) -> impl IntoElement {
    div()
        .w_full()
        .px(px(14.0))
        .py(px(10.0))
        .rounded(LayoutTokens::radius_card())
        .bg(tokens.accent_soft)
        .border_1()
        .border_color(tokens.accent)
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
                .child(
                    Icon::new(IconName::Sparkles)
                        .size(px(15.0))
                        .text_color(tokens.accent),
                )
                .child(
                    div()
                        .text_size(px(12.5))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(tokens.text_strong)
                        .child(t!("versions.content_updates_banner", count = count).to_string()),
                ),
        )
        .child(
            Button::new("inst-content-update-all")
                .primary()
                .icon(IconName::Download)
                .label(if busy {
                    t!("versions.content_updating").to_string()
                } else {
                    t!("versions.content_update_all").to_string()
                })
                .disabled(busy)
                .on_click(move |_, _, cx| {
                    res_maintenance::apply_instance_updates(cx, instance_id.clone());
                }),
        )
}

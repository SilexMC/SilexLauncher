//! 实例详情页「内容」标签视图（自动纳管、筛选、本地导入、全局复用、更新与 GC）。

mod library_drawer;
mod row;
mod toolbar;

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use gpui_kit::assets::IconName;
use gpui_kit::component::Disableable as _;
use gpui_kit::component::Icon;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::{Context, FontWeight, Image, IntoElement, ParentElement, Styled, div, px};
use rust_i18n::t;
use silex_content::modrinth::ResourceUpdateCandidate;
use silex_content::store::{InstanceResourceView, LinkMode};
use silex_core::instance::InstanceRecord;

use crate::components::{EmptyState, InlineHint, Tone};
use crate::pages::instances::InstancesPage;
use crate::state::AppState;
use crate::state::instances::resources::helpers::count_by_filter;
use crate::state::instances::resources::{ResourceFilterKind, maintenance as res_maintenance};
use crate::theme::{LayoutTokens, SilexTheme, ThemeTokens};

/// 内容标签渲染所需的只读状态快照。
struct ContentTabSnapshot {
    toolbar: toolbar::ToolbarSnapshot,
    filtered_items: Vec<InstanceResourceView>,
    updates: Vec<ResourceUpdateCandidate>,
    updating_single_path: Option<String>,
    last_error: Option<String>,
    icon_cache: HashMap<String, Arc<Image>>,
    installed_hashes: HashSet<String>,
    has_search: bool,
}

/// 渲染实例详情页「内容」标签。
pub(crate) fn render_content_tab(
    page: &InstancesPage,
    inst: &InstanceRecord,
    cx: &mut Context<InstancesPage>,
) -> impl IntoElement {
    let tokens = SilexTheme::tokens(cx);
    let inst_id = inst.manifest.id.clone();
    let snap = read_content_snapshot(inst_id.clone(), cx);

    let any_updating = snap.toolbar.updating || snap.updating_single_path.is_some();
    let library_drawer_open = snap.toolbar.library_drawer_open;
    let syncing = snap.toolbar.syncing;
    let total_count = snap.toolbar.total_count;

    let mut container = div()
        .flex()
        .flex_col()
        .gap(px(12.0))
        .child(toolbar::render_content_toolbar(page, snap.toolbar, tokens));

    if let Some(err) = snap.last_error {
        container = container.child(InlineHint::new(Tone::Danger, err));
    }

    if !snap.updates.is_empty() {
        container = container.child(render_updates_banner(
            snap.updates.len(),
            any_updating,
            inst_id.clone(),
            tokens,
        ));
    }

    if library_drawer_open {
        container = container.child(library_drawer::render_library_drawer(
            page,
            inst_id.clone(),
            snap.installed_hashes,
            tokens,
            cx,
        ));
    }

    let list_body = render_content_list_body(
        snap.filtered_items,
        &snap.updates,
        &snap.icon_cache,
        snap.updating_single_path.as_deref(),
        (syncing, total_count, snap.has_search, any_updating),
        inst_id,
        tokens,
    );

    container.child(list_body)
}

/// 从资源状态实体读取本帧渲染所需的完整快照。
fn read_content_snapshot(instance_id: String, cx: &Context<InstancesPage>) -> ContentTabSnapshot {
    let res = cx.global::<AppState>().resources.read(cx);
    let filter_counts = [
        res.items.len(),
        count_by_filter(&res.items, ResourceFilterKind::Mod),
        count_by_filter(&res.items, ResourceFilterKind::ResourcePack),
        count_by_filter(&res.items, ResourceFilterKind::ShaderPack),
    ];
    let enabled_count = res.items.iter().filter(|v| v.reference.enabled).count();
    let linked_count = res
        .items
        .iter()
        .filter(|v| matches!(v.reference.link_mode, LinkMode::HardLink))
        .count();
    let installed_hashes = res
        .items
        .iter()
        .map(|v| v.reference.blob_sha256.clone())
        .collect();

    ContentTabSnapshot {
        toolbar: toolbar::ToolbarSnapshot {
            filter: res.filter,
            total_count: res.items.len(),
            enabled_count,
            linked_count,
            filter_counts,
            syncing: res.syncing,
            checking_updates: res.checking_updates,
            updating: res.updating,
            gc_running: res.gc_running,
            library_drawer_open: res.library_drawer_open,
            instance_id,
        },
        filtered_items: res.filtered_items().into_iter().cloned().collect(),
        updates: res.updates.clone(),
        updating_single_path: res.updating_single_path.clone(),
        last_error: res.last_error.clone(),
        icon_cache: res.icon_cache.clone(),
        installed_hashes,
        has_search: !res.search_query.trim().is_empty(),
    }
}

/// 渲染资源列表主体或空状态卡片。
fn render_content_list_body(
    filtered_items: Vec<InstanceResourceView>,
    updates: &[ResourceUpdateCandidate],
    icon_cache: &HashMap<String, Arc<Image>>,
    updating_single_path: Option<&str>,
    flags: (bool, usize, bool, bool),
    inst_id: String,
    tokens: ThemeTokens,
) -> impl IntoElement {
    let (syncing, total_count, has_search, any_updating) = flags;
    if filtered_items.is_empty() {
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
        return div()
            .w_full()
            .py(px(36.0))
            .rounded(LayoutTokens::radius_card())
            .bg(tokens.surface_card)
            .border_1()
            .border_color(tokens.border_card)
            .child(EmptyState::new(icon, message))
            .into_any_element();
    }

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
                updating_single_path == Some(view.reference.relative_path.as_str());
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

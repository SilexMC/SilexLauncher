//! 实例详情页「内容」标签视图（单行工具栏、三列表格卡片、全局复用抽屉与更新提示）。

mod library_drawer;
mod row;
mod snapshots_drawer;
mod toolbar;
mod toolbar_filters;
pub(crate) mod version_switch_modal;
mod version_switch_row;

use std::collections::HashSet;

use gpui_kit::assets::IconName;
use gpui_kit::component::Disableable as _;
use gpui_kit::component::Icon;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::{Context, FontWeight, IntoElement, ParentElement, Styled, div, px};
use rust_i18n::t;
use silex_content::modrinth::{ResourceUpdateCandidate, UpdateDependencyPlan};
use silex_content::store::{InstanceResourceView, InstanceSnapshot};
use silex_core::instance::InstanceRecord;

use crate::features::instances::InstancesPage;
use crate::features::instances::resources::maintenance as res_maintenance;
use crate::state::AppState;
use crate::state::downloads::community::icons::CachedIcon;
use crate::ui::theme::{LayoutTokens, SilexTheme, ThemeTokens};
use crate::ui::widgets::{EmptyState, InlineHint, Tone};

/// 内容标签渲染所需的只读状态快照。
struct ContentTabSnapshot {
    toolbar: toolbar::ToolbarSnapshot,
    filtered_items: Vec<(InstanceResourceView, Option<CachedIcon>)>,
    updates: Vec<ResourceUpdateCandidate>,
    update_dep_plan: Option<UpdateDependencyPlan>,
    snapshots: Vec<InstanceSnapshot>,
    snapshots_drawer_open: bool,
    rolling_back: bool,
    updating_single_path: Option<String>,
    last_error: Option<String>,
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

    let any_updating =
        snap.toolbar.updating || snap.updating_single_path.is_some() || snap.rolling_back;
    let library_drawer_open = snap.toolbar.library_drawer_open;
    let snapshots_drawer_open = snap.snapshots_drawer_open;
    let syncing = snap.toolbar.syncing;
    let total_count = snap.toolbar.total_count;

    let mut container = div()
        .flex()
        .flex_col()
        .gap(px(14.0))
        .child(toolbar::render_content_toolbar(page, snap.toolbar, tokens));

    if let Some(err) = snap.last_error {
        container = container.child(InlineHint::new(Tone::Danger, err));
    }

    if !snap.updates.is_empty() {
        container = container.child(render_updates_banner(
            snap.updates.len(),
            snap.update_dep_plan.as_ref(),
            any_updating,
            inst_id.clone(),
            tokens,
        ));
    }

    if snapshots_drawer_open {
        container = container.child(snapshots_drawer::render_snapshots_drawer(
            inst_id.clone(),
            &snap.snapshots,
            any_updating,
            snap.rolling_back,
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

    let mod_list_style = cx.global::<AppState>().config.mod_list_style;
    let list_body = render_content_list_body(
        snap.filtered_items,
        &snap.updates,
        snap.updating_single_path.as_deref(),
        (syncing, total_count, snap.has_search, any_updating),
        inst_id,
        inst.manifest.mc_version.clone(),
        inst.manifest.loader.kind,
        mod_list_style,
        tokens,
    );

    container.child(list_body)
}

/// 从资源状态实体读取本帧渲染所需的完整快照。
fn read_content_snapshot(instance_id: String, cx: &Context<InstancesPage>) -> ContentTabSnapshot {
    let res = crate::features::instances::ResourcesStoreGlobal::entity(cx).read(cx);
    let installed_hashes = res
        .items
        .iter()
        .map(|v| v.reference.blob_sha256.clone())
        .collect();

    let filtered_items = res
        .filtered_items()
        .into_iter()
        .map(|view| {
            let icon = res.icon_cache.get(&view.reference.blob_sha256);
            (view.clone(), icon)
        })
        .collect();

    ContentTabSnapshot {
        toolbar: toolbar::ToolbarSnapshot {
            filter: res.filter,
            total_count: res.items.len(),
            syncing: res.syncing,
            checking_updates: res.checking_updates,
            updating: res.updating,
            rolling_back: res.rolling_back,
            library_drawer_open: res.library_drawer_open,
            snapshots_drawer_open: res.snapshots_drawer_open,
            snapshots_count: res.snapshots.len(),
            instance_id,
        },
        filtered_items,
        updates: res.updates.clone(),
        update_dep_plan: res.update_dep_plan.clone(),
        snapshots: res.snapshots.clone(),
        snapshots_drawer_open: res.snapshots_drawer_open,
        rolling_back: res.rolling_back,
        updating_single_path: res.updating_single_path.clone(),
        last_error: res.last_error.clone(),
        installed_hashes,
        has_search: !res.search_query.trim().is_empty(),
    }
}

/// 渲染资源三列表格主体或空状态卡片。
#[allow(clippy::too_many_arguments)]
fn render_content_list_body(
    filtered_items: Vec<(InstanceResourceView, Option<CachedIcon>)>,
    updates: &[ResourceUpdateCandidate],
    updating_single_path: Option<&str>,
    flags: (bool, usize, bool, bool),
    inst_id: String,
    mc_version: String,
    loader_kind: silex_core::instance::LoaderKind,
    mod_list_style: silex_core::config::ModListStyle,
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
            .py(px(44.0))
            .rounded(LayoutTokens::radius_card())
            .bg(tokens.surface_card)
            .border_1()
            .border_color(tokens.border_card)
            .child(EmptyState::new(icon, message))
            .into_any_element();
    }

    let total_rows = filtered_items.len();
    div()
        .w_full()
        .rounded(LayoutTokens::radius_card())
        .bg(tokens.surface_card)
        .border_1()
        .border_color(tokens.border_card)
        .overflow_hidden()
        .flex()
        .flex_col()
        .child(render_table_header(tokens))
        .children(
            filtered_items
                .into_iter()
                .enumerate()
                .map(|(idx, (view, icon))| {
                    let candidate = updates
                        .iter()
                        .find(|c| c.reference.relative_path == view.reference.relative_path)
                        .cloned();
                    let is_updating_this =
                        updating_single_path == Some(view.reference.relative_path.as_str());
                    row::render_content_row(
                        idx,
                        idx + 1 == total_rows,
                        view,
                        icon,
                        candidate,
                        is_updating_this,
                        any_updating,
                        inst_id.clone(),
                        mc_version.clone(),
                        loader_kind,
                        mod_list_style,
                        tokens,
                    )
                }),
        )
        .into_any_element()
}

fn render_table_header(tokens: ThemeTokens) -> impl IntoElement {
    div()
        .w_full()
        .h(px(36.0))
        .px(px(16.0))
        .rounded_t(LayoutTokens::radius_card())
        .bg(tokens.surface_item)
        .border_b_1()
        .border_color(tokens.border_subtle)
        .flex()
        .flex_row()
        .items_center()
        .gap(px(12.0))
        .text_size(px(12.0))
        .font_weight(FontWeight::MEDIUM)
        .text_color(tokens.text_muted)
        .child(
            div()
                .flex_1()
                .min_w_0()
                .child(t!("versions.content_col_project").to_string()),
        )
        .child(
            div()
                .w(px(340.0))
                .flex_shrink_0()
                .child(t!("versions.content_col_version").to_string()),
        )
        .child(
            div()
                .w(px(84.0))
                .flex_shrink_0()
                .flex()
                .justify_end()
                .child(t!("versions.content_col_actions").to_string()),
        )
}

fn render_updates_banner(
    count: usize,
    dep_plan: Option<&UpdateDependencyPlan>,
    busy: bool,
    instance_id: String,
    tokens: ThemeTokens,
) -> impl IntoElement {
    let missing_deps_summary = dep_plan
        .filter(|plan| !plan.missing_dependencies.is_empty())
        .map(|plan| {
            let names: Vec<String> = plan
                .missing_dependencies
                .iter()
                .take(3)
                .map(|req| {
                    let name = req.version.name.trim();
                    if !name.is_empty() {
                        name.to_owned()
                    } else if let Some(file) = req.version.primary_file() {
                        file.filename.clone()
                    } else {
                        req.version.project_id.clone()
                    }
                })
                .collect();
            let mut joined = names.join("、");
            if plan.missing_dependencies.len() > 3 {
                joined.push_str("...");
            }
            t!(
                "versions.content_updates_new_deps",
                count = plan.missing_dependencies.len(),
                names = joined
            )
            .to_string()
        });

    let mut left = div()
        .flex_1()
        .min_w_0()
        .flex()
        .flex_col()
        .gap(px(4.0))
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
        );

    if let Some(summary) = missing_deps_summary {
        left = left.child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(6.0))
                .pl(px(23.0))
                .child(
                    Icon::new(IconName::Package)
                        .size(px(13.0))
                        .text_color(tokens.accent),
                )
                .child(
                    div()
                        .text_size(px(12.0))
                        .text_color(tokens.text_secondary)
                        .child(summary),
                ),
        );
    }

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
        .child(left)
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

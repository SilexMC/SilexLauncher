//! Modrinth 资源详情页协调入口。

mod deps;
mod header;
mod version_row;
mod versions;

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::Button;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Context, InteractiveElement, IntoElement, ParentElement, SharedString, Styled, Window, div, px,
};
use rust_i18n::t;
use silex_content::modrinth::{DependencyPlan, ProjectDetail, ProjectType, ProjectVersion};

use crate::features::community::core::CommunityStoreState;
use crate::features::community::core::icons::CachedIcon;
use crate::features::community::core::model::version_grouping::{
    CachedDetailGroups, VersionMcGroup, build_cached_detail_groups,
};
use crate::features::community::view::CommunityView;
use crate::features::community::view::detail::versions::VersionGroupsProps;
use crate::features::community::view::widgets::card_shell;
use crate::features::community::view::{project_type_icon, target_picker};
use crate::features::community::{
    DetailVersionFilter, InstalledResourcesSnapshot, instance_loader_slug, is_release_mc_version,
    mc_version_major_series,
};
use crate::ui::theme::{LayoutTokens, SilexTheme, ThemeTokens};
use crate::ui::widgets::{EmptyState, InlineHint, Tone};

struct DetailViewSnapshot {
    detail: Option<Arc<ProjectDetail>>,
    project_icon: Option<CachedIcon>,
    versions: Arc<[ProjectVersion]>,
    cached_groups: Option<Arc<CachedDetailGroups>>,
    dep_projects: HashMap<String, Arc<ProjectDetail>>,
    dep_icons: HashMap<String, CachedIcon>,
    expanded: Arc<HashSet<String>>,
    dep_overrides: Arc<HashMap<String, bool>>,
    version_filter: DetailVersionFilter,
    loading: bool,
    plan: Option<Arc<DependencyPlan>>,
    planning_deps: bool,
    installing: bool,
    installed_snapshot: Arc<InstalledResourcesSnapshot>,
    last_error: Option<String>,
}

fn read_detail_view_snapshot(cx: &Context<CommunityView>) -> DetailViewSnapshot {
    let mr = crate::features::community::CommunityStoreGlobal::entity(cx).read(cx);
    let detail = mr.detail.selected_project.as_ref().map(Arc::clone);
    let Some(project) = detail.as_ref() else {
        // 详情主体尚未就绪时跳过版本分组与依赖映射的全量克隆
        return DetailViewSnapshot {
            detail: None,
            project_icon: None,
            versions: Arc::from([]),
            cached_groups: None,
            dep_projects: HashMap::new(),
            dep_icons: HashMap::new(),
            expanded: Arc::new(HashSet::new()),
            dep_overrides: Arc::new(HashMap::new()),
            version_filter: DetailVersionFilter::All,
            loading: mr.detail.loading,
            plan: None,
            planning_deps: mr.install.planning_deps,
            installing: mr.install.installing,
            installed_snapshot: Arc::clone(&mr.install.installed_snapshot),
            last_error: mr.last_error.clone(),
        };
    };

    let project_icon = project.icon_url.as_deref().and_then(|u| mr.cached_icon(u));
    let has_versions_view = !(mr.detail.selected_versions.is_empty() && mr.detail.loading);
    let (dep_projects, dep_icons, expanded, dep_overrides) = if has_versions_view {
        let dep_icons = mr
            .detail
            .dependency_projects
            .iter()
            .filter_map(|(id, dep)| {
                let icon = dep.icon_url.as_deref().and_then(|u| mr.cached_icon(u))?;
                Some((id.clone(), icon))
            })
            .collect();
        (
            mr.detail.dependency_projects.clone(),
            dep_icons,
            Arc::clone(&mr.detail.expanded_version_groups),
            Arc::clone(&mr.detail.dep_section_overrides),
        )
    } else {
        (
            HashMap::new(),
            HashMap::new(),
            Arc::new(HashSet::new()),
            Arc::new(HashMap::new()),
        )
    };
    DetailViewSnapshot {
        detail,
        project_icon,
        versions: Arc::clone(&mr.detail.selected_versions),
        cached_groups: mr.detail.cached_groups.as_ref().map(Arc::clone),
        dep_projects,
        dep_icons,
        expanded,
        dep_overrides,
        version_filter: mr.detail.version_filter.clone(),
        loading: mr.detail.loading,
        plan: mr.install.dependency_plan.as_ref().map(Arc::clone),
        planning_deps: mr.install.planning_deps,
        installing: mr.install.installing,
        installed_snapshot: Arc::clone(&mr.install.installed_snapshot),
        last_error: mr.last_error.clone(),
    }
}

fn ensure_cached_detail_groups(
    cached_groups: Option<Arc<CachedDetailGroups>>,
    versions: &[ProjectVersion],
    project_type: ProjectType,
    cx: &mut Context<CommunityView>,
) -> Arc<CachedDetailGroups> {
    let mismatch_target = {
        let mr = crate::features::community::CommunityStoreGlobal::entity(cx).read(cx);
        let ver = crate::features::instances::InstanceStoreGlobal::entity(cx).read(cx);
        let (target_mc, target_loader): (Option<&str>, Option<&str>) =
            if project_type == ProjectType::Modpack {
                (
                    mr.search.game_version.as_deref(),
                    mr.search.loader.as_deref(),
                )
            } else {
                let target_inst = mr
                    .install
                    .target_instance_id
                    .as_deref()
                    .and_then(|id| ver.instances.iter().find(|i| i.manifest.id == id))
                    .or_else(|| ver.active_instance());
                match target_inst {
                    Some(inst) => (
                        Some(inst.manifest.mc_version.as_str()),
                        instance_loader_slug(inst.manifest.loader.kind),
                    ),
                    None => (
                        mr.search.game_version.as_deref(),
                        mr.search.loader.as_deref(),
                    ),
                }
            };
        if let Some(ref cached) = cached_groups
            && cached.matches(project_type, target_mc, target_loader)
        {
            None
        } else {
            Some((
                target_mc.map(str::to_owned),
                target_loader.map(str::to_owned),
            ))
        }
    };

    match (cached_groups, mismatch_target) {
        (Some(cached), None) => cached,
        (_, Some((target_mc, target_loader))) => {
            let rebuilt = Arc::new(build_cached_detail_groups(
                versions,
                project_type,
                target_mc,
                target_loader,
            ));
            let mr = crate::features::community::CommunityStoreGlobal::entity(cx);
            mr.update(cx, |s, _| {
                s.set_cached_detail_groups(Arc::clone(&rebuilt));
            });
            rebuilt
        }
        (None, None) => Arc::new(build_cached_detail_groups(
            versions,
            project_type,
            None,
            None,
        )),
    }
}

fn filter_detail_groups<'a>(
    cached_groups: &'a CachedDetailGroups,
    version_filter: &DetailVersionFilter,
) -> Vec<&'a VersionMcGroup> {
    match version_filter {
        DetailVersionFilter::All => cached_groups.groups.iter().collect(),
        DetailVersionFilter::Series(target) => cached_groups
            .groups
            .iter()
            .filter(|g| mc_version_major_series(&g.mc_version).as_deref() == Some(target.as_str()))
            .collect(),
        DetailVersionFilter::Snapshots => cached_groups
            .groups
            .iter()
            .filter(|g| !g.mc_version.is_empty() && !is_release_mc_version(&g.mc_version))
            .collect(),
    }
}

fn render_detail_top_bar() -> impl IntoElement {
    div().w_full().flex().flex_row().items_center().child(
        Button::new("mr-detail-back-btn")
            .icon(IconName::ArrowLeft)
            .label(t!("downloads.community_back_to_list").to_string())
            .on_click(|_, _, cx| {
                let mr = crate::features::community::CommunityStoreGlobal::entity(cx);
                mr.update(cx, CommunityStoreState::close_detail);
            }),
    )
}

fn render_missing_detail_card(
    project_type: ProjectType,
    loading: bool,
    last_error: Option<String>,
    tokens: ThemeTokens,
) -> impl IntoElement {
    let body = if loading {
        EmptyState::new(
            project_type_icon(project_type),
            t!("common.loading").to_string(),
        )
    } else {
        EmptyState::new(
            IconName::CircleAlert,
            last_error.unwrap_or_else(|| t!("downloads.community_empty_title").to_string()),
        )
    };
    card_shell(tokens).py(px(40.0)).child(body)
}

#[derive(Clone, Copy)]
struct ControlsCardProps<'a> {
    cached_groups: &'a CachedDetailGroups,
    version_filter: &'a DetailVersionFilter,
    project_type: ProjectType,
    tokens: ThemeTokens,
}

fn render_controls_card(
    page: &CommunityView,
    props: ControlsCardProps<'_>,
    window: &mut Window,
    cx: &mut Context<CommunityView>,
) -> impl IntoElement {
    let ControlsCardProps {
        cached_groups,
        version_filter,
        project_type,
        tokens,
    } = props;
    let show_quick_filter = !cached_groups.major_series.is_empty() || cached_groups.has_snapshots;
    card_shell(tokens)
        .px(px(14.0))
        .py(px(11.0))
        .flex()
        .flex_col()
        .gap(px(10.0))
        .when(show_quick_filter, |card| {
            card.child(header::render_detail_version_filter_row(
                &cached_groups.major_series,
                cached_groups.has_snapshots,
                version_filter,
                tokens,
            ))
            .child(div().h(px(1.0)).w_full().bg(tokens.border_subtle))
        })
        .child(target_picker::render_target_picker_embedded(
            page,
            project_type,
            target_picker::TargetPickerMode::Detail,
            tokens,
            window,
            cx,
        ))
}

/// 渲染 Modrinth 资源详情页。
pub(super) fn render_detail_view(
    page: &CommunityView,
    project_type: ProjectType,
    window: &mut Window,
    cx: &mut Context<CommunityView>,
) -> impl IntoElement {
    let tokens = SilexTheme::tokens(cx);
    let snapshot = read_detail_view_snapshot(cx);

    let mut scroll_col = div()
        .id("mr-detail-scroll")
        .flex_1()
        .min_h_0()
        .w_full()
        .p(px(LayoutTokens::PAGE_PADDING))
        .flex()
        .flex_col()
        .gap(px(14.0))
        .child(render_detail_top_bar());

    let Some(project) = snapshot.detail else {
        return scroll_col
            .child(render_missing_detail_card(
                project_type,
                snapshot.loading,
                snapshot.last_error,
                tokens,
            ))
            .overflow_y_scrollbar()
            .id("mr-detail-scrollbar")
            .into_any_element();
    };

    let cached_groups =
        ensure_cached_detail_groups(snapshot.cached_groups, &snapshot.versions, project_type, cx);
    let groups = filter_detail_groups(&cached_groups, &snapshot.version_filter);
    let is_project_installed = project_type != ProjectType::Modpack
        && snapshot
            .installed_snapshot
            .is_project_installed(&project.id);
    let title_for_install: SharedString = project.title.clone().into();

    scroll_col = scroll_col
        .child(header::render_project_header(
            &project,
            snapshot.project_icon,
            project_type,
            is_project_installed,
            tokens,
        ))
        .child(render_controls_card(
            page,
            ControlsCardProps {
                cached_groups: &cached_groups,
                version_filter: &snapshot.version_filter,
                project_type,
                tokens,
            },
            window,
            cx,
        ))
        .when_some(snapshot.last_error, |col, err| {
            col.child(InlineHint::new(Tone::Danger, err))
        });

    if snapshot.planning_deps {
        scroll_col = scroll_col.child(InlineHint::new(
            Tone::Info,
            t!("downloads.dep_checking").to_string(),
        ));
    } else if let Some(dep_plan) = snapshot.plan {
        scroll_col = scroll_col.child(deps::render_dependency_banner(
            dep_plan,
            project_type,
            title_for_install.clone(),
            snapshot.installing,
            tokens,
        ));
    }

    if snapshot.versions.is_empty() && snapshot.loading {
        scroll_col = scroll_col.child(card_shell(tokens).py(px(32.0)).child(EmptyState::new(
            project_type_icon(project_type),
            t!("common.loading").to_string(),
        )));
    } else {
        scroll_col = scroll_col.child(versions::render_version_groups(
            VersionGroupsProps {
                groups,
                versions: &snapshot.versions,
                expanded: &snapshot.expanded,
                dep_projects: &snapshot.dep_projects,
                dep_icons: &snapshot.dep_icons,
                dep_overrides: &snapshot.dep_overrides,
                project_type,
                project_title: title_for_install,
                modpack_input: page.modpack_name_input.clone(),
                installing: snapshot.installing,
                installed_snapshot: &snapshot.installed_snapshot,
                tokens,
            },
            window,
            cx,
        ));
    }

    scroll_col
        .overflow_y_scrollbar()
        .id("mr-detail-scrollbar")
        .into_any_element()
}

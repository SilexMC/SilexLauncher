//! Modrinth 资源详情页协调入口。

mod deps;
mod header;
mod version_row;
mod versions;

use std::collections::HashMap;
use std::sync::Arc;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::Button;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{Context, InteractiveElement, IntoElement, ParentElement, Styled, Window, div, px};
use rust_i18n::t;
use silex_content::modrinth::ProjectType;

use crate::features::community::core::icons::CachedIcon;
use crate::features::community::core::model::version_grouping::{
    VersionMcGroup, build_cached_detail_groups,
};
use crate::features::community::view::CommunityView;
use crate::features::community::view::detail::versions::VersionGroupsProps;
use crate::features::community::view::widgets::card_shell;
use crate::features::community::view::{project_type_icon, target_picker};
use crate::features::community::{
    DetailVersionFilter, instance_loader_slug, is_release_mc_version, mc_version_major_series,
};
use crate::ui::theme::{LayoutTokens, SilexTheme};
use crate::ui::widgets::{EmptyState, InlineHint, Tone};

/// 渲染 Modrinth 资源详情页。
pub(super) fn render_detail_view(
    page: &CommunityView,
    project_type: ProjectType,
    window: &mut Window,
    cx: &mut Context<CommunityView>,
) -> impl IntoElement {
    let tokens = SilexTheme::tokens(cx);
    let (
        detail,
        project_icon,
        versions,
        cached_groups,
        dep_projects,
        dep_icons,
        expanded,
        dep_overrides,
        version_filter,
        loading,
        plan,
        planning_deps,
        installing,
        installed_snapshot,
        last_error,
    ) = {
        let mr = crate::features::community::CommunityStoreGlobal::entity(cx).read(cx);
        let project_icon = mr
            .selected_project
            .as_ref()
            .and_then(|p| p.icon_url.as_deref())
            .and_then(|u| mr.cached_icon(u));
        let dep_icons: HashMap<String, CachedIcon> = mr
            .dependency_projects
            .iter()
            .filter_map(|(id, dep)| {
                let icon = dep.icon_url.as_deref().and_then(|u| mr.cached_icon(u))?;
                Some((id.clone(), icon))
            })
            .collect();
        (
            mr.selected_project.clone(),
            project_icon,
            Arc::clone(&mr.selected_versions),
            mr.cached_detail_groups.clone(),
            mr.dependency_projects.clone(),
            dep_icons,
            mr.expanded_version_groups.clone(),
            mr.dep_section_overrides.clone(),
            mr.detail_version_filter.clone(),
            mr.detail_loading,
            mr.dependency_plan.clone(),
            mr.planning_deps,
            mr.installing,
            Arc::clone(&mr.installed_snapshot),
            mr.last_error.clone(),
        )
    };

    let top_bar = div().w_full().flex().flex_row().items_center().child(
        Button::new("mr-detail-back-btn")
            .icon(IconName::ArrowLeft)
            .label(t!("downloads.community_back_to_list").to_string())
            .on_click(|_, _, cx| {
                let mr = crate::features::community::CommunityStoreGlobal::entity(cx);
                mr.update(cx, |s, cx| s.close_detail(cx));
            }),
    );

    let mut scroll_col = div()
        .id("mr-detail-scroll")
        .flex_1()
        .min_h_0()
        .w_full()
        .p(px(LayoutTokens::PAGE_PADDING))
        .flex()
        .flex_col()
        .gap(px(14.0))
        .child(top_bar);

    let Some(project) = detail else {
        let body = if loading {
            EmptyState::new(
                project_type_icon(project_type),
                t!("common.loading").to_string(),
            )
        } else {
            EmptyState::new(
                IconName::CircleAlert,
                last_error
                    .clone()
                    .unwrap_or_else(|| t!("downloads.community_empty_title").to_string()),
            )
        };
        return scroll_col
            .child(card_shell(tokens).py(px(40.0)).child(body))
            .overflow_y_scrollbar()
            .id("mr-detail-scrollbar")
            .into_any_element();
    };

    let title_for_install = project.title.clone();
    let modpack_input = page.modpack_name_input.clone();

    let (target_mc, target_loader) = if project_type == ProjectType::Modpack {
        let mr = crate::features::community::CommunityStoreGlobal::entity(cx).read(cx);
        (mr.game_version.clone(), mr.loader.clone())
    } else {
        let mr = crate::features::community::CommunityStoreGlobal::entity(cx).read(cx);
        let ver = crate::features::instances::InstanceStoreGlobal::entity(cx).read(cx);
        let target_inst = mr
            .target_instance_id
            .as_deref()
            .and_then(|id| ver.instances.iter().find(|i| i.manifest.id == id))
            .or_else(|| ver.active_instance());
        match target_inst {
            Some(inst) => (
                Some(inst.manifest.mc_version.clone()),
                instance_loader_slug(inst.manifest.loader.kind).map(str::to_owned),
            ),
            None => (mr.game_version.clone(), mr.loader.clone()),
        }
    };

    let cached_groups = match cached_groups {
        Some(cached)
            if cached.matches(project_type, target_mc.as_deref(), target_loader.as_deref()) =>
        {
            cached
        }
        _ => {
            let rebuilt = Arc::new(build_cached_detail_groups(
                &versions,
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
    };
    let show_quick_filter = !cached_groups.major_series.is_empty() || cached_groups.has_snapshots;

    let groups: Vec<&VersionMcGroup> = match &version_filter {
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
    };

    let is_project_installed = project_type != ProjectType::Modpack
        && installed_snapshot.is_project_installed(&project.id);

    let controls_card = card_shell(tokens)
        .px(px(14.0))
        .py(px(11.0))
        .flex()
        .flex_col()
        .gap(px(10.0))
        .when(show_quick_filter, |card| {
            card.child(header::render_detail_version_filter_row(
                &cached_groups.major_series,
                cached_groups.has_snapshots,
                &version_filter,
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
        ));

    scroll_col = scroll_col
        .child(header::render_project_header(
            &project,
            project_icon,
            project_type,
            is_project_installed,
            tokens,
        ))
        .child(controls_card)
        .when_some(last_error, |col, err| {
            col.child(InlineHint::new(Tone::Danger, err))
        });

    if planning_deps {
        scroll_col = scroll_col.child(InlineHint::new(
            Tone::Info,
            t!("downloads.dep_checking").to_string(),
        ));
    } else if let Some(dep_plan) = plan {
        scroll_col = scroll_col.child(deps::render_dependency_banner(
            dep_plan,
            project_type,
            title_for_install.clone(),
            installing,
            tokens,
        ));
    }

    if versions.is_empty() && loading {
        scroll_col = scroll_col.child(card_shell(tokens).py(px(32.0)).child(EmptyState::new(
            project_type_icon(project_type),
            t!("common.loading").to_string(),
        )));
    } else {
        scroll_col = scroll_col.child(versions::render_version_groups(
            VersionGroupsProps {
                groups,
                versions: &versions,
                expanded: &expanded,
                dep_projects: &dep_projects,
                dep_icons: &dep_icons,
                dep_overrides: &dep_overrides,
                project_type,
                project_title: title_for_install,
                modpack_input,
                installing,
                installed_snapshot: &installed_snapshot,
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

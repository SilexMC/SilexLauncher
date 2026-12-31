//! Modrinth 详情页按加载器 + Minecraft 版本分组的可折叠版本列表。

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use gpui_kit::assets::IconName;
use gpui_kit::component::Icon;
use gpui_kit::component::input::InputState;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Context, Entity, FontWeight, InteractiveElement, IntoElement, ParentElement, SharedString,
    StatefulInteractiveElement, Styled, Window, div, px,
};
use rust_i18n::t;
use silex_content::modrinth::{ProjectDetail, ProjectType, ProjectVersion};

use crate::app::downloads::DownloadTaskItem;
use crate::features::community::core::actions as modrinth_actions;
use crate::features::community::core::icons::CachedIcon;
use crate::features::community::view::CommunityView;
use crate::features::community::view::detail::deps::{
    DependencySectionProps, estimate_drawer_dep_height, render_dependency_section,
};
use crate::features::community::view::detail::version_row::{VersionRowProps, render_version_row};
use crate::features::community::view::widgets::card_shell;
use crate::features::community::{InstalledResourcesSnapshot, VersionMcGroup};
use crate::ui::theme::{LayoutTokens, ThemeTokens};
use crate::ui::widgets::motion::{CascadeMotion, accordion_progress, cascade_row_entrance_with_id};
use crate::ui::widgets::{EmptyState, StatusBadge, Tone};

const ESTIMATED_ROW_HEIGHT_PX: f32 = 64.0;
const DRAWER_MAX_HEIGHT_BUFFER_PX: f32 = 48.0;

/// 版本分组列表渲染参数。
pub(super) struct VersionGroupsProps<'a> {
    pub(super) groups: Vec<&'a VersionMcGroup>,
    pub(super) versions: &'a Arc<[ProjectVersion]>,
    pub(super) expanded: &'a HashSet<String>,
    pub(super) dep_projects: &'a HashMap<String, Arc<ProjectDetail>>,
    pub(super) dep_icons: &'a HashMap<String, CachedIcon>,
    pub(super) dep_overrides: &'a HashMap<String, bool>,
    pub(super) project_type: ProjectType,
    pub(super) project_title: SharedString,
    pub(super) modpack_input: Entity<InputState>,
    pub(super) installing: bool,
    pub(super) installed_snapshot: &'a InstalledResourcesSnapshot,
    pub(super) tokens: ThemeTokens,
}

/// 渲染按加载器 + MC 版本分组的可折叠版本列表。
pub(super) fn render_version_groups(
    props: VersionGroupsProps<'_>,
    window: &mut Window,
    cx: &mut Context<CommunityView>,
) -> impl IntoElement + use<> {
    let VersionGroupsProps {
        groups,
        versions,
        expanded,
        dep_projects,
        dep_icons,
        dep_overrides,
        project_type,
        project_title,
        modpack_input,
        installing,
        installed_snapshot,
        tokens,
    } = props;

    let mut col = div().w_full().flex().flex_col().gap(px(10.0)).child(
        div()
            .text_size(px(14.0))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(tokens.text_strong)
            .child(t!("downloads.community_versions_title").to_string()),
    );

    if groups.is_empty() {
        return col.child(card_shell(tokens).py(px(28.0)).child(EmptyState::new(
            IconName::Box,
            t!("downloads.community_no_versions").to_string(),
        )));
    }

    let download_store = crate::app::downloads::DownloadStoreGlobal::entity(cx);

    for (g_idx, group) in groups.into_iter().enumerate() {
        let is_open = expanded.contains(&group.key);
        let group_key: SharedString = group.key.clone().into();
        let recommended = group.recommended;
        let anim_id: SharedString = format!("mr-ver-anim-{}", group.key).into();
        let expand_progress = accordion_progress(anim_id, is_open, window, cx);
        let show_drawer = is_open || expand_progress > 0.01;
        let card_group: SharedString = format!("mr-ver-card-group-{}", group.key).into();

        let header_title = format_group_title(group);
        let count = group.version_indices.len();

        let req_key = format!("req:{}", group.key);
        let opt_key = format!("opt:{}", group.key);
        let req_open = dep_overrides.get(&req_key).copied().unwrap_or(true);
        let opt_open = dep_overrides.get(&opt_key).copied().unwrap_or(false);
        let has_req = !group.required_dep_ids.is_empty();
        let has_opt = !group.optional_dep_ids.is_empty();
        let has_any_deps = has_req || has_opt;

        let dep_height = estimate_drawer_dep_height(
            has_req,
            req_open,
            group.required_dep_ids.len(),
            has_opt,
            opt_open,
            group.optional_dep_ids.len(),
        );
        let max_drawer_h =
            (count as f32 * ESTIMATED_ROW_HEIGHT_PX + dep_height + DRAWER_MAX_HEIGHT_BUFFER_PX)
                .max(140.0);

        let header = render_group_header(GroupHeaderProps {
            g_idx,
            group_key: group_key.clone(),
            header_title,
            count,
            recommended,
            is_open,
            show_drawer,
            card_group: card_group.clone(),
            tokens,
        });

        let mut card = div()
            .group(card_group)
            .w_full()
            .rounded(LayoutTokens::radius_card())
            .bg(tokens.surface_card)
            .border_1()
            .border_color(if is_open {
                tokens.accent.opacity(0.45)
            } else {
                tokens.border_card
            })
            .hover(move |s| s.border_color(tokens.accent.opacity(0.55)))
            .shadow(tokens.shadow_card())
            .overflow_hidden()
            .flex()
            .flex_col()
            .child(header);

        if show_drawer {
            let mut body = div()
                .w_full()
                .px(px(12.0))
                .pt(px(8.0))
                .pb(px(12.0))
                .flex()
                .flex_col()
                .gap(px(4.0));

            if has_req {
                body = body.child(render_dependency_section(DependencySectionProps {
                    header_id: ("mr-req-dep-hdr", g_idx),
                    section_key: req_key,
                    default_open: true,
                    title: t!("downloads.dep_required_section").to_string(),
                    dep_ids: &group.required_dep_ids,
                    dep_projects,
                    dep_icons,
                    is_open: req_open,
                    tokens,
                }));
            }
            if has_opt {
                body = body.child(render_dependency_section(DependencySectionProps {
                    header_id: ("mr-opt-dep-hdr", g_idx),
                    section_key: opt_key,
                    default_open: false,
                    title: t!("downloads.dep_optional_section").to_string(),
                    dep_ids: &group.optional_dep_ids,
                    dep_projects,
                    dep_icons,
                    is_open: opt_open,
                    tokens,
                }));
            }
            if has_any_deps {
                body = body.child(
                    div()
                        .px(px(6.0))
                        .pt(px(6.0))
                        .pb(px(2.0))
                        .text_size(px(12.5))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(tokens.text_muted)
                        .child(t!("downloads.community_versions_title").to_string()),
                );
            }

            let reveal_key = (group_key.clone(), count, is_open);
            for (v_idx, &ver_idx) in group.version_indices.iter().enumerate() {
                let Some(ver) = versions.get(ver_idx) else {
                    continue;
                };
                let row_anim_id: SharedString = format!("mr-ver-row-{group_key}-{v_idx}").into();
                let (opacity, offset) = cascade_row_entrance_with_id(
                    row_anim_id,
                    reveal_key.clone(),
                    v_idx,
                    CascadeMotion::new(20, 8.0),
                    window,
                    cx,
                );
                let is_installed = project_type != ProjectType::Modpack
                    && installed_snapshot.is_version_installed(ver);
                let install_ratio = download_store
                    .read(cx)
                    .running_task_for_version(&ver.id)
                    .map(DownloadTaskItem::progress_ratio);
                body = body.child(div().opacity(opacity).mt(offset).child(render_version_row(
                    VersionRowProps {
                        key: (g_idx, v_idx),
                        versions,
                        ver_idx,
                        ver,
                        project_type,
                        project_title: project_title.clone(),
                        modpack_input:
                            (project_type == ProjectType::Modpack).then(|| modpack_input.clone()),
                        installing,
                        install_ratio,
                        is_installed,
                        tokens,
                    },
                )));
            }

            card = card.child(
                div()
                    .w_full()
                    .max_h(px(max_drawer_h * expand_progress))
                    .overflow_hidden()
                    .opacity(expand_progress)
                    .mt(px(-6.0 * (1.0 - expand_progress)))
                    .child(div().h(px(1.0)).w_full().bg(tokens.border_subtle))
                    .child(body),
            );
        }

        col = col.child(card);
    }

    col
}

fn format_group_title(group: &VersionMcGroup) -> String {
    match (&group.loader_label, group.mc_version.is_empty()) {
        (Some(loader), false) => format!("{loader} {}", group.mc_version),
        (Some(loader), true) => loader.clone(),
        (None, false) => format!("Minecraft {}", group.mc_version),
        (None, true) => t!("downloads.community_other_version").to_string(),
    }
}

struct GroupHeaderProps {
    g_idx: usize,
    group_key: SharedString,
    header_title: String,
    count: usize,
    recommended: bool,
    is_open: bool,
    show_drawer: bool,
    card_group: SharedString,
    tokens: ThemeTokens,
}

fn render_group_header(props: GroupHeaderProps) -> impl IntoElement + use<> {
    let GroupHeaderProps {
        g_idx,
        group_key,
        header_title,
        count,
        recommended,
        is_open,
        show_drawer,
        card_group,
        tokens,
    } = props;

    div()
        .id(("mr-ver-group", g_idx))
        .w_full()
        .h(px(50.0))
        .px(px(16.0))
        .when(show_drawer, |el| el.rounded_t(LayoutTokens::radius_card()))
        .when(!show_drawer, |el| el.rounded(LayoutTokens::radius_card()))
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .cursor_pointer()
        .hover(move |s| s.bg(tokens.accent_soft.opacity(0.32)))
        .on_click(move |_, _, cx| {
            let mr = crate::features::community::CommunityStoreGlobal::entity(cx);
            let is_expanded = mr.update(cx, |s, cx| s.toggle_version_group(group_key.as_ref(), cx));
            if is_expanded {
                modrinth_actions::ensure_expanded_dependencies_loaded(cx);
            }
        })
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(8.0))
                .child(
                    div()
                        .text_size(px(14.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(if is_open {
                            tokens.accent
                        } else {
                            tokens.text_strong
                        })
                        .group_hover(card_group.clone(), move |s| s.text_color(tokens.accent))
                        .child(header_title),
                )
                .when(recommended, |row| {
                    row.child(
                        StatusBadge::new(t!("downloads.loader_recommended").to_string())
                            .tone(Tone::Accent),
                    )
                })
                .child(StatusBadge::new(count.to_string())),
        )
        .child(
            div()
                .text_color(if is_open {
                    tokens.accent
                } else {
                    tokens.text_muted
                })
                .group_hover(card_group, move |s| s.text_color(tokens.accent))
                .child(
                    Icon::new(if is_open {
                        IconName::ChevronUp
                    } else {
                        IconName::ChevronRight
                    })
                    .size(px(15.0)),
                ),
        )
}

//! Modrinth 资源详情页（头部摘要、安装目标与前置依赖检查横幅）。

use std::collections::HashMap;

use gpui_kit::assets::IconName;
use gpui_kit::component::Disableable as _;
use gpui_kit::component::Icon;
use gpui_kit::component::Sizable as _;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, ClipboardItem, Context, FontWeight, InteractiveElement, IntoElement, ObjectFit,
    ParentElement, StatefulInteractiveElement, Styled, StyledImage as _, Window, div, img, px,
};
use rust_i18n::t;
use silex_content::modrinth::{DependencyPlan, InstallTarget, ProjectDetail, ProjectType};

use crate::components::{EmptyState, InlineHint, StatusBadge, Tone};
use crate::pages::downloads::DownloadsPage;
use crate::pages::downloads::community::{detail_versions, project_type_icon, target_picker};
use crate::state::downloads::community::icons::CachedIcon;
use crate::state::downloads::community::{
    DetailVersionFilter, build_install_target, collect_detail_version_filters,
    format_compact_count, group_versions_by_mc, install as modrinth_install, instance_loader_slug,
    is_release_mc_version, mc_version_major_series, prioritize_groups_for_target,
};
use crate::state::{AppState, ToastKind};
use crate::theme::{LayoutTokens, SilexTheme, ThemeTokens};

/// 渲染 Modrinth 资源详情页。
pub(super) fn render_detail_view(
    page: &DownloadsPage,
    project_type: ProjectType,
    window: &mut Window,
    cx: &mut Context<DownloadsPage>,
) -> impl IntoElement {
    let tokens = SilexTheme::tokens(cx);
    let (
        detail,
        project_icon,
        versions,
        dep_projects,
        dep_icons,
        expanded,
        dep_overrides,
        version_filter,
        loading,
        plan,
        planning_deps,
        installing,
        last_error,
    ) = {
        let mr = cx.global::<AppState>().community.read(cx);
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
            mr.selected_versions.clone(),
            mr.dependency_projects.clone(),
            dep_icons,
            mr.expanded_version_groups.clone(),
            mr.dep_section_overrides.clone(),
            mr.detail_version_filter.clone(),
            mr.detail_loading,
            mr.dependency_plan.clone(),
            mr.planning_deps,
            mr.installing,
            mr.last_error.clone(),
        )
    };

    let top_bar = div().w_full().flex().flex_row().items_center().child(
        Button::new("mr-detail-back-btn")
            .icon(IconName::ArrowLeft)
            .label(t!("downloads.community_back_to_list").to_string())
            .on_click(|_, _, cx| {
                let mr = cx.global::<AppState>().community.clone();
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
        let mr = cx.global::<AppState>().community.read(cx);
        (mr.game_version.clone(), mr.loader.clone())
    } else {
        let app = cx.global::<AppState>();
        let mr = app.community.read(cx);
        let ver = app.instances.read(cx);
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

    let mut all_groups = group_versions_by_mc(&versions, project_type);
    let (major_series, has_snapshots) = collect_detail_version_filters(&all_groups);
    prioritize_groups_for_target(
        &mut all_groups,
        project_type,
        target_mc.as_deref(),
        target_loader.as_deref(),
    );
    let show_quick_filter = !major_series.is_empty() || has_snapshots;

    let groups = match &version_filter {
        DetailVersionFilter::All => all_groups,
        DetailVersionFilter::Series(target) => all_groups
            .into_iter()
            .filter(|g| mc_version_major_series(&g.mc_version).as_deref() == Some(target.as_str()))
            .collect(),
        DetailVersionFilter::Snapshots => all_groups
            .into_iter()
            .filter(|g| !g.mc_version.is_empty() && !is_release_mc_version(&g.mc_version))
            .collect(),
    };

    scroll_col = scroll_col
        .child(render_project_header(
            &project,
            project_icon,
            project_type,
            tokens,
        ))
        .when(show_quick_filter, |col| {
            col.child(render_detail_version_filter_bar(
                major_series,
                has_snapshots,
                &version_filter,
                tokens,
            ))
        })
        .child(target_picker::render_target_picker(
            page,
            project_type,
            tokens,
            window,
            cx,
        ))
        .when_some(last_error, |col, err| {
            col.child(InlineHint::new(Tone::Danger, err))
        });

    if planning_deps {
        scroll_col = scroll_col.child(InlineHint::new(
            Tone::Info,
            t!("downloads.dep_checking").to_string(),
        ));
    } else if let Some(dep_plan) = plan {
        scroll_col = scroll_col.child(render_dependency_banner(
            dep_plan,
            project_type,
            title_for_install.clone(),
            installing,
            tokens,
        ));
    }

    scroll_col = scroll_col.child(detail_versions::render_version_groups(
        groups,
        &expanded,
        &dep_projects,
        &dep_icons,
        &dep_overrides,
        project_type,
        title_for_install,
        modpack_input,
        installing,
        tokens,
        window,
        cx,
    ));

    scroll_col
        .overflow_y_scrollbar()
        .id("mr-detail-scrollbar")
        .into_any_element()
}

fn render_detail_version_filter_bar(
    major_series: Vec<String>,
    has_snapshots: bool,
    active: &DetailVersionFilter,
    tokens: ThemeTokens,
) -> impl IntoElement + use<> {
    let active_owned = active.clone();

    let pills_strip = div()
        .id("mr-detail-ver-strip")
        .flex_1()
        .min_w_0()
        .flex()
        .flex_row()
        .flex_nowrap()
        .items_center()
        .gap(px(4.0))
        .overflow_x_scroll()
        .child(render_quick_version_pill(
            ("mr-detail-ver-all", 0usize),
            t!("downloads.community_all").to_string(),
            active_owned == DetailVersionFilter::All,
            tokens,
            |_, _, cx| {
                let mr = cx.global::<AppState>().community.clone();
                mr.update(cx, |s, cx| {
                    s.set_detail_version_filter(DetailVersionFilter::All, cx);
                });
            },
        ))
        .children(major_series.into_iter().enumerate().map(|(idx, series)| {
            let is_active =
                matches!(&active_owned, DetailVersionFilter::Series(cur) if cur == &series);
            let series_click = series.clone();
            render_quick_version_pill(
                ("mr-detail-ver-series", idx),
                series,
                is_active,
                tokens,
                move |_, _, cx| {
                    let mr = cx.global::<AppState>().community.clone();
                    mr.update(cx, |s, cx| {
                        s.set_detail_version_filter(
                            DetailVersionFilter::Series(series_click.clone()),
                            cx,
                        );
                    });
                },
            )
        }))
        .when(has_snapshots, |row| {
            row.child(render_quick_version_pill(
                ("mr-detail-ver-snap", 0usize),
                t!("downloads.community_snapshots").to_string(),
                active_owned == DetailVersionFilter::Snapshots,
                tokens,
                |_, _, cx| {
                    let mr = cx.global::<AppState>().community.clone();
                    mr.update(cx, |s, cx| {
                        s.set_detail_version_filter(DetailVersionFilter::Snapshots, cx);
                    });
                },
            ))
        });

    card_shell(tokens)
        .px(px(14.0))
        .py(px(9.0))
        .flex()
        .flex_row()
        .flex_nowrap()
        .items_center()
        .gap(px(6.0))
        .child(
            div()
                .text_size(px(12.5))
                .font_weight(FontWeight::MEDIUM)
                .text_color(tokens.text_muted)
                .flex_shrink_0()
                .whitespace_nowrap()
                .child(t!("downloads.community_detail_version_filter").to_string()),
        )
        .child(pills_strip)
}

fn render_quick_version_pill<F>(
    id: (&'static str, usize),
    label: String,
    active: bool,
    tokens: ThemeTokens,
    on_click: F,
) -> impl IntoElement + use<F>
where
    F: Fn(&gpui_kit::ClickEvent, &mut Window, &mut App) + 'static,
{
    div()
        .id(id)
        .flex_shrink_0()
        .whitespace_nowrap()
        .px(px(8.0))
        .py(px(3.5))
        .rounded(LayoutTokens::radius_pill())
        .cursor_pointer()
        .text_size(px(12.5))
        .font_weight(if active {
            FontWeight::SEMIBOLD
        } else {
            FontWeight::MEDIUM
        })
        .bg(if active {
            tokens.accent
        } else {
            gpui_kit::transparent_black()
        })
        .text_color(if active {
            tokens.bg_window
        } else {
            tokens.accent
        })
        .hover(move |s| {
            if active {
                s.bg(tokens.accent)
            } else {
                s.bg(tokens.accent.opacity(0.14))
            }
        })
        .on_click(on_click)
        .child(label)
}

pub(super) fn card_shell(tokens: ThemeTokens) -> gpui_kit::Div {
    div()
        .w_full()
        .rounded(LayoutTokens::radius_card())
        .bg(tokens.surface_card)
        .border_1()
        .border_color(tokens.border_card)
        .shadow(tokens.shadow_card())
}

fn render_project_header(
    project: &ProjectDetail,
    project_icon: Option<CachedIcon>,
    project_type: ProjectType,
    tokens: ThemeTokens,
) -> impl IntoElement + use<> {
    let loaders: Vec<String> = project.loaders.iter().take(6).cloned().collect();
    let categories: Vec<String> = project.categories.iter().take(6).cloned().collect();
    let modrinth_url = build_modrinth_url(project, project_type);
    let mcmod_url = silex_content::mcmod::project_wiki_url(
        project.project_type.unwrap_or(project_type),
        &project.slug,
        &project.title,
    );
    let copy_title = project.title.clone();

    let header_icon = {
        let base = div()
            .size(px(56.0))
            .flex_shrink_0()
            .rounded(LayoutTokens::radius_card())
            .overflow_hidden()
            .flex()
            .items_center()
            .justify_center();

        if let Some(cached) = project_icon {
            let mut inner = div()
                .size_full()
                .overflow_hidden()
                .rounded(LayoutTokens::radius_card());
            if cached.light_backdrop {
                inner = inner.bg(gpui_kit::rgb(0xFFFFFF));
            }
            base.bg(tokens.surface_item)
                .border_1()
                .border_color(tokens.border_subtle)
                .child(
                    inner.child(
                        img(cached.image)
                            .size_full()
                            .rounded(LayoutTokens::radius_card())
                            .object_fit(ObjectFit::Cover),
                    ),
                )
        } else {
            base.bg(tokens.accent_soft)
                .border_1()
                .border_color(tokens.accent.opacity(0.35))
                .child(
                    Icon::new(project_type_icon(project_type))
                        .size(px(26.0))
                        .text_color(tokens.accent),
                )
        }
    };

    card_shell(tokens)
        .p(px(18.0))
        .flex()
        .flex_row()
        .items_start()
        .gap(px(16.0))
        .child(header_icon)
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(6.0))
                .child(
                    div()
                        .text_size(px(18.0))
                        .font_weight(FontWeight::BOLD)
                        .text_color(tokens.text_strong)
                        .child(project.title.clone()),
                )
                .child(
                    div()
                        .text_size(px(13.0))
                        .text_color(tokens.text_secondary)
                        .child(project.description.clone()),
                )
                .child(
                    div()
                        .pt(px(4.0))
                        .flex()
                        .flex_row()
                        .flex_wrap()
                        .gap(px(6.0))
                        .child(
                            StatusBadge::new(format!(
                                "{} {}",
                                format_compact_count(project.downloads),
                                t!("downloads.community_downloads_label")
                            ))
                            .tone(Tone::Accent),
                        )
                        .child(
                            StatusBadge::new(format!(
                                "{} {}",
                                format_compact_count(project.followers),
                                t!("downloads.community_follows_label")
                            ))
                            .tone(Tone::Neutral),
                        )
                        .children(
                            loaders
                                .into_iter()
                                .map(|l| StatusBadge::new(l).tone(Tone::Info)),
                        )
                        .children(categories.into_iter().map(StatusBadge::new)),
                )
                .child(
                    div()
                        .pt(px(6.0))
                        .flex()
                        .flex_row()
                        .flex_wrap()
                        .items_center()
                        .gap(px(8.0))
                        .child(
                            Button::new("mr-detail-open-modrinth")
                                .small()
                                .icon(IconName::Globe)
                                .label(t!("downloads.community_open_modrinth").to_string())
                                .on_click(move |_, _, cx| cx.open_url(&modrinth_url)),
                        )
                        .child(
                            Button::new("mr-detail-open-mcmod")
                                .small()
                                .icon(IconName::BookOpen)
                                .label(t!("downloads.community_open_mcmod").to_string())
                                .on_click(move |_, _, cx| cx.open_url(&mcmod_url)),
                        )
                        .child(
                            Button::new("mr-detail-copy-name")
                                .small()
                                .icon(IconName::Copy)
                                .on_click(move |_, _, cx| {
                                    cx.write_to_clipboard(ClipboardItem::new_string(
                                        copy_title.clone(),
                                    ));
                                    AppState::push_toast(
                                        cx,
                                        ToastKind::Success,
                                        t!("downloads.community_name_copied").to_string(),
                                    );
                                }),
                        ),
                ),
        )
}

fn build_modrinth_url(project: &ProjectDetail, project_type: ProjectType) -> String {
    let segment = match project.project_type.unwrap_or(project_type) {
        ProjectType::Mod => "mod",
        ProjectType::Modpack => "modpack",
        ProjectType::ResourcePack => "resourcepack",
        ProjectType::Shader => "shader",
        ProjectType::DataPack => "datapack",
        ProjectType::Unknown => "project",
    };
    let key = if project.slug.trim().is_empty() {
        project.id.as_str()
    } else {
        project.slug.as_str()
    };
    format!("https://modrinth.com/{segment}/{key}")
}

fn render_dependency_banner(
    plan: DependencyPlan,
    project_type: ProjectType,
    project_title: String,
    installing: bool,
    tokens: ThemeTokens,
) -> impl IntoElement + use<> {
    let dep_count = plan.dependencies.len();
    let skipped = plan.skipped_existing_projects.len();
    let root_ver = plan.root.clone();

    div()
        .w_full()
        .p(px(14.0))
        .rounded(LayoutTokens::radius_card())
        .bg(tokens.surface_card_elevated)
        .border_1()
        .border_color(tokens.accent.opacity(0.40))
        .flex()
        .flex_col()
        .gap(px(10.0))
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .text_size(px(13.5))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(tokens.text_strong)
                        .child(t!("downloads.dep_plan_title").to_string()),
                )
                .child(
                    Button::new("mr-dep-close-btn")
                        .icon(IconName::X)
                        .on_click(|_, _, cx| {
                            let mr = cx.global::<AppState>().community.clone();
                            mr.update(cx, |s, cx| s.clear_dependency_plan(cx));
                        }),
                ),
        )
        .child(if dep_count == 0 {
            InlineHint::new(Tone::Success, t!("downloads.dep_none_needed").to_string())
                .into_any_element()
        } else {
            div()
                .flex()
                .flex_col()
                .gap(px(8.0))
                .child(
                    div()
                        .text_size(px(12.5))
                        .text_color(tokens.text_secondary)
                        .child(t!("downloads.dep_to_install_count", count = dep_count).to_string()),
                )
                .child(div().flex().flex_row().flex_wrap().gap(px(6.0)).children(
                    plan.dependencies.into_iter().map(|dep| {
                        StatusBadge::new(format!("{} ({})", dep.name, dep.version_number))
                            .tone(Tone::Warning)
                    }),
                ))
                .into_any_element()
        })
        .when(skipped > 0, |col| {
            col.child(
                div()
                    .text_size(px(12.0))
                    .text_color(tokens.text_muted)
                    .child(t!("downloads.dep_skipped_count", count = skipped).to_string()),
            )
        })
        .child(
            div().flex().flex_row().justify_end().child(
                Button::new("mr-dep-install-btn")
                    .primary()
                    .icon(IconName::Download)
                    .disabled(installing)
                    .label(if installing {
                        t!("downloads.community_installing").to_string()
                    } else {
                        t!("downloads.dep_install_with_deps").to_string()
                    })
                    .on_click(move |_, _, cx| {
                        if let Some(target) = resolve_install_target(project_type, cx) {
                            modrinth_install::install_project_version(
                                cx,
                                project_title.clone(),
                                root_ver.clone(),
                                target,
                            );
                        }
                    }),
            ),
        )
}

pub(super) fn resolve_install_target(
    project_type: ProjectType,
    cx: &mut App,
) -> Option<InstallTarget> {
    let (inst_id, world_folder) = {
        let app = cx.global::<AppState>();
        let mr = app.community.read(cx);
        let ver = app.instances.read(cx);
        let id = mr
            .target_instance_id
            .clone()
            .or_else(|| ver.active_instance().map(|i| i.manifest.id.clone()));
        (id, mr.target_world_folder.clone())
    };
    let Some(instance_id) = inst_id else {
        AppState::push_toast(
            cx,
            ToastKind::Warning,
            t!("downloads.target_select_instance_first").to_string(),
        );
        return None;
    };
    let target = build_install_target(project_type, &instance_id, world_folder.as_deref());
    if target.is_none() && project_type == ProjectType::DataPack {
        AppState::push_toast(
            cx,
            ToastKind::Warning,
            t!("downloads.target_select_world_first").to_string(),
        );
    }
    target
}

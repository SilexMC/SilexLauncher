//! Modrinth 资源详情页（头部摘要、安装目标与前置依赖检查横幅）。

use gpui_kit::assets::IconName;
use gpui_kit::component::Disableable as _;
use gpui_kit::component::Icon;
use gpui_kit::component::Sizable as _;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, ClipboardItem, Context, FontWeight, InteractiveElement, IntoElement, ParentElement,
    Styled, Window, div, px,
};
use rust_i18n::t;
use silex_content::modrinth::{DependencyPlan, InstallTarget, ProjectDetail, ProjectType};

use crate::components::{EmptyState, InlineHint, StatusBadge, Tone};
use crate::pages::downloads::DownloadsPage;
use crate::pages::downloads::community::{detail_versions, project_type_icon, target_picker};
use crate::state::downloads::community::{
    build_install_target, format_compact_count, group_versions_by_mc, install as modrinth_install,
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
    let (detail, versions, expanded, loading, plan, planning_deps, installing, last_error) = {
        let mr = cx.global::<AppState>().community.read(cx);
        (
            mr.selected_project.clone(),
            mr.selected_versions.clone(),
            mr.expanded_version_groups.clone(),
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

    scroll_col = scroll_col
        .child(render_project_header(&project, project_type, tokens))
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

    let groups = group_versions_by_mc(&versions);
    scroll_col = scroll_col.child(detail_versions::render_version_groups(
        groups,
        &expanded,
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

    card_shell(tokens)
        .p(px(18.0))
        .flex()
        .flex_row()
        .items_start()
        .gap(px(16.0))
        .child(
            div()
                .size(px(56.0))
                .flex_shrink_0()
                .rounded(LayoutTokens::radius_card())
                .bg(tokens.accent_soft)
                .border_1()
                .border_color(tokens.accent.opacity(0.35))
                .flex()
                .items_center()
                .justify_center()
                .child(
                    Icon::new(project_type_icon(project_type))
                        .size(px(26.0))
                        .text_color(tokens.accent),
                ),
        )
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

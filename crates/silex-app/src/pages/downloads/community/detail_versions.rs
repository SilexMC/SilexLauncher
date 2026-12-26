//! Modrinth 详情页按加载器 + Minecraft 版本分组的可折叠版本列表（对齐 PCL CE 前置资源卡片 + 极简版本行）。

use std::collections::{HashMap, HashSet};

use gpui_kit::assets::IconName;
use gpui_kit::component::Disableable as _;
use gpui_kit::component::Icon;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::InputState;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Context, Entity, FontWeight, InteractiveElement, IntoElement, ObjectFit, ParentElement,
    SharedString, StatefulInteractiveElement, Styled, StyledImage as _, Window, div, img, px,
};
use rust_i18n::t;
use silex_content::modrinth::{ProjectDetail, ProjectType, ProjectVersion, VersionType};

use crate::components::motion::{accordion_progress, cascade_row_entrance_with_id};
use crate::components::{EmptyState, StatusBadge, Tone};
use crate::pages::downloads::DownloadsPage;
use crate::pages::downloads::community::detail::{card_shell, resolve_install_target};
use crate::state::AppState;
use crate::state::downloads::community::icons::CachedIcon;
use crate::state::downloads::community::{
    VersionMcGroup, actions as modrinth_actions, format_compact_count, format_file_size,
    install as modrinth_install, required_dependency_count,
};
use crate::theme::{LayoutTokens, ThemeTokens};

const ESTIMATED_ROW_HEIGHT_PX: f32 = 64.0;
const ESTIMATED_DEP_CARD_HEIGHT_PX: f32 = 76.0;
const ESTIMATED_DEP_HEADER_HEIGHT_PX: f32 = 40.0;
const DRAWER_MAX_HEIGHT_BUFFER_PX: f32 = 48.0;

/// 渲染按加载器 + MC 版本分组的可折叠版本列表（含必要/可选前置资源卡片、弹性开合与圆角悬停）。
#[allow(clippy::too_many_arguments)]
pub(super) fn render_version_groups(
    groups: Vec<VersionMcGroup>,
    expanded: &HashSet<String>,
    dep_projects: &HashMap<String, ProjectDetail>,
    dep_icons: &HashMap<String, CachedIcon>,
    dep_overrides: &HashMap<String, bool>,
    project_type: ProjectType,
    project_title: String,
    modpack_input: Entity<InputState>,
    installing: bool,
    tokens: ThemeTokens,
    window: &mut Window,
    cx: &mut Context<DownloadsPage>,
) -> impl IntoElement + use<> {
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

    for (g_idx, group) in groups.into_iter().enumerate() {
        let is_open = expanded.contains(&group.key);
        let group_key = group.key.clone();
        let recommended = group.recommended;
        let anim_id: SharedString = format!("mr-ver-anim-{}", group.key).into();
        let expand_progress = accordion_progress(anim_id, is_open, window, cx);
        let show_drawer = is_open || expand_progress > 0.01;
        let card_group: SharedString = format!("mr-ver-card-group-{}", group.key).into();

        let header_title = format_group_title(&group);
        let count = group.versions.len();

        let req_key = format!("req:{}", group.key);
        let opt_key = format!("opt:{}", group.key);
        let req_open = dep_overrides.get(&req_key).copied().unwrap_or(true);
        let opt_open = dep_overrides.get(&opt_key).copied().unwrap_or(false);
        let has_req = !group.required_dep_ids.is_empty();
        let has_opt = !group.optional_dep_ids.is_empty();
        let has_any_deps = has_req || has_opt;

        let dep_height = (if has_req {
            ESTIMATED_DEP_HEADER_HEIGHT_PX
                + if req_open {
                    group.required_dep_ids.len() as f32 * ESTIMATED_DEP_CARD_HEIGHT_PX
                } else {
                    0.0
                }
        } else {
            0.0
        }) + (if has_opt {
            ESTIMATED_DEP_HEADER_HEIGHT_PX
                + if opt_open {
                    group.optional_dep_ids.len() as f32 * ESTIMATED_DEP_CARD_HEIGHT_PX
                } else {
                    0.0
                }
        } else {
            0.0
        }) + (if has_any_deps { 32.0 } else { 0.0 });

        let max_drawer_h =
            (count as f32 * ESTIMATED_ROW_HEIGHT_PX + dep_height + DRAWER_MAX_HEIGHT_BUFFER_PX)
                .max(140.0);

        let header = render_group_header(
            g_idx,
            group_key.clone(),
            header_title,
            count,
            recommended,
            is_open,
            show_drawer,
            card_group.clone(),
            tokens,
        );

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
                body = body.child(render_dependency_section(
                    ("mr-req-dep-hdr", g_idx),
                    req_key,
                    true,
                    t!("downloads.dep_required_section").to_string(),
                    &group.required_dep_ids,
                    dep_projects,
                    dep_icons,
                    req_open,
                    tokens,
                ));
            }
            if has_opt {
                body = body.child(render_dependency_section(
                    ("mr-opt-dep-hdr", g_idx),
                    opt_key,
                    false,
                    t!("downloads.dep_optional_section").to_string(),
                    &group.optional_dep_ids,
                    dep_projects,
                    dep_icons,
                    opt_open,
                    tokens,
                ));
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
            for (v_idx, ver) in group.versions.into_iter().enumerate() {
                let row_anim_id: SharedString =
                    format!("mr-ver-row-{group_key}-{v_idx}").into();
                let (opacity, offset) = cascade_row_entrance_with_id(
                    row_anim_id,
                    reveal_key.clone(),
                    v_idx,
                    20,
                    8.0,
                    window,
                    cx,
                );
                body = body.child(div().opacity(opacity).mt(offset).child(render_version_row(
                    (g_idx, v_idx),
                    ver,
                    project_type,
                    project_title.clone(),
                    modpack_input.clone(),
                    installing,
                    tokens,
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

#[allow(clippy::too_many_arguments)]
fn render_dependency_section(
    header_id: (&'static str, usize),
    section_key: String,
    default_open: bool,
    title: String,
    dep_ids: &[String],
    dep_projects: &HashMap<String, ProjectDetail>,
    dep_icons: &HashMap<String, CachedIcon>,
    is_open: bool,
    tokens: ThemeTokens,
) -> impl IntoElement + use<> {
    let count = dep_ids.len();
    let mut section = div()
        .w_full()
        .flex()
        .flex_col()
        .gap(px(4.0))
        .child(
            div()
                .id(header_id)
                .w_full()
                .px(px(6.0))
                .py(px(6.0))
                .rounded(LayoutTokens::radius_sm())
                .cursor_pointer()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .hover(move |s| s.bg(tokens.surface_item_hover))
                .on_click(move |_, _, cx| {
                    let mr = cx.global::<AppState>().community.clone();
                    mr.update(cx, |s, cx| {
                        s.toggle_dep_section(&section_key, default_open, cx);
                    });
                })
                .child(
                    div()
                        .text_size(px(13.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(tokens.text_strong)
                        .child(format!("{title} ({count})")),
                )
                .child(
                    Icon::new(if is_open {
                        IconName::ChevronUp
                    } else {
                        IconName::ChevronDown
                    })
                    .size(px(14.0))
                    .text_color(tokens.text_muted),
                ),
        );

    if is_open {
        let mut list = div().w_full().flex().flex_col().gap(px(4.0));
        for (idx, dep_id) in dep_ids.iter().enumerate() {
            let detail = dep_projects.get(dep_id).cloned();
            let icon = dep_icons.get(dep_id).cloned();
            let card_id = header_id.1 * 100 + idx;
            list = list.child(render_dependency_card(
                card_id,
                dep_id.clone(),
                detail,
                icon,
                tokens,
            ));
        }
        section = section.child(list);
    }

    section
}

fn render_dependency_card(
    card_id: usize,
    dep_id: String,
    detail: Option<ProjectDetail>,
    icon: Option<CachedIcon>,
    tokens: ThemeTokens,
) -> impl IntoElement + use<> {
    let (title, description, downloads) = match detail {
        Some(p) => (p.title, p.description, Some(p.downloads)),
        None => (dep_id.clone(), String::new(), None),
    };

    let icon_el = match icon {
        Some(cached) => {
            let mut inner = div().size_full().overflow_hidden().rounded(px(8.0));
            if cached.light_backdrop {
                inner = inner.bg(gpui_kit::rgb(0xFFFFFF));
            }
            div()
                .size(px(40.0))
                .rounded(px(8.0))
                .bg(tokens.surface_item)
                .border_1()
                .border_color(tokens.border_subtle)
                .overflow_hidden()
                .child(
                    inner.child(
                        img(cached.image)
                            .size_full()
                            .rounded(px(8.0))
                            .object_fit(ObjectFit::Cover),
                    ),
                )
                .into_any_element()
        }
        None => div()
            .size(px(40.0))
            .rounded(px(8.0))
            .bg(tokens.accent_soft)
            .flex()
            .items_center()
            .justify_center()
            .child(
                Icon::new(IconName::Puzzle)
                    .size(px(20.0))
                    .text_color(tokens.accent),
            )
            .into_any_element(),
    };

    div()
        .id(("mr-dep-card", card_id))
        .w_full()
        .px(px(10.0))
        .py(px(8.0))
        .rounded(LayoutTokens::radius_sm())
        .border_1()
        .border_color(gpui_kit::transparent_black())
        .cursor_pointer()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(12.0))
        .hover(move |s| {
            s.bg(tokens.surface_item_hover)
                .border_color(tokens.border_subtle)
        })
        .on_click(move |_, _, cx| {
            modrinth_actions::open_project_detail(cx, dep_id.clone());
        })
        .child(div().flex_shrink_0().child(icon_el))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(2.0))
                .child(
                    div()
                        .text_size(px(13.5))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(tokens.text_strong)
                        .truncate()
                        .child(title),
                )
                .when(!description.is_empty(), |col| {
                    col.child(
                        div()
                            .text_size(px(12.0))
                            .text_color(tokens.text_muted)
                            .truncate()
                            .child(description),
                    )
                })
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(12.0))
                        .text_size(px(11.5))
                        .text_color(tokens.text_subtle)
                        .when_some(downloads, |row, dl| {
                            row.child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(4.0))
                                    .child(Icon::new(IconName::Download).size(px(11.5)))
                                    .child(format_compact_count(dl)),
                            )
                        })
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(4.0))
                                .child(Icon::new(IconName::Globe).size(px(11.5)))
                                .child("Modrinth"),
                        ),
                ),
        )
        .child(
            Icon::new(IconName::ChevronRight)
                .size(px(14.0))
                .text_color(tokens.text_subtle),
        )
}

#[allow(clippy::too_many_arguments)]
fn render_group_header(
    g_idx: usize,
    group_key: String,
    header_title: String,
    count: usize,
    recommended: bool,
    is_open: bool,
    show_drawer: bool,
    card_group: SharedString,
    tokens: ThemeTokens,
) -> impl IntoElement + use<> {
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
            let mr = cx.global::<AppState>().community.clone();
            mr.update(cx, |s, cx| s.toggle_version_group(&group_key, cx));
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
                    row.child(StatusBadge::new("推荐").tone(Tone::Accent))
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

fn render_version_row(
    key: (usize, usize),
    ver: ProjectVersion,
    project_type: ProjectType,
    project_title: String,
    modpack_input: Entity<InputState>,
    installing: bool,
    tokens: ThemeTokens,
) -> impl IntoElement + use<> {
    let row_id = key.0 * 1000 + key.1;
    let info = render_version_row_info(&ver, tokens);
    let actions = render_version_row_actions(
        row_id,
        ver,
        project_type,
        project_title,
        modpack_input,
        installing,
    );

    div()
        .id(("mr-ver-row-el", row_id))
        .w_full()
        .px(px(10.0))
        .py(px(8.0))
        .rounded(LayoutTokens::radius_sm())
        .border_1()
        .border_color(gpui_kit::transparent_black())
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .gap(px(12.0))
        .hover(move |s| {
            s.bg(tokens.surface_item_hover)
                .border_color(tokens.border_subtle)
        })
        .child(info)
        .child(actions)
}

fn render_version_row_info(ver: &ProjectVersion, tokens: ThemeTokens) -> impl IntoElement + use<> {
    let (ch_letter, ch_bg, ch_fg) = match ver.version_type {
        VersionType::Release => ("R", tokens.status_success_bg, tokens.status_success),
        VersionType::Beta => ("B", tokens.status_warning_bg, tokens.status_warning),
        VersionType::Alpha => ("A", tokens.status_danger_bg, tokens.status_danger),
        VersionType::Unknown => ("?", tokens.surface_item, tokens.text_muted),
    };

    let primary_label = ver
        .primary_file()
        .map(|f| {
            f.filename
                .strip_suffix(".jar")
                .or_else(|| f.filename.strip_suffix(".zip"))
                .or_else(|| f.filename.strip_suffix(".mrpack"))
                .unwrap_or(&f.filename)
                .to_owned()
        })
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| ver.version_number.clone());

    let mut meta_parts = vec![primary_label];
    let req_deps = required_dependency_count(ver);
    if req_deps > 0 {
        meta_parts.push(t!("downloads.dep_count_inline", count = req_deps).to_string());
    }
    if let Some(file) = ver.primary_file() {
        meta_parts.push(format_file_size(file.size));
    }
    if ver.downloads > 0 {
        meta_parts.push(
            t!(
                "downloads.ver_downloads_inline",
                count = format_compact_count(ver.downloads)
            )
            .to_string(),
        );
    }
    let meta_line = meta_parts.join("  |  ");

    div()
        .flex_1()
        .min_w_0()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(12.0))
        .child(
            div()
                .flex_shrink_0()
                .size(px(32.0))
                .rounded(px(8.0))
                .bg(ch_bg)
                .border_1()
                .border_color(ch_fg.opacity(0.35))
                .flex()
                .items_center()
                .justify_center()
                .text_size(px(13.0))
                .font_weight(FontWeight::BOLD)
                .text_color(ch_fg)
                .child(ch_letter),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(2.0))
                .child(
                    div()
                        .text_size(px(13.5))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(tokens.text_strong)
                        .truncate()
                        .child(ver.name.clone()),
                )
                .child(
                    div()
                        .text_size(px(12.0))
                        .text_color(tokens.text_muted)
                        .truncate()
                        .child(meta_line),
                ),
        )
}

fn render_version_row_actions(
    row_id: usize,
    ver: ProjectVersion,
    project_type: ProjectType,
    project_title: String,
    modpack_input: Entity<InputState>,
    installing: bool,
) -> impl IntoElement + use<> {
    div()
        .flex_shrink_0()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(8.0))
        .child(
            Button::new(("mr-install-ver", row_id))
                .primary()
                .icon(IconName::Download)
                .disabled(installing)
                .label(if installing {
                    t!("downloads.community_installing").to_string()
                } else {
                    t!("downloads.install").to_string()
                })
                .on_click(move |_, _, cx| {
                    if project_type == ProjectType::Modpack {
                        let name = modpack_input.read(cx).value().to_string();
                        modrinth_install::install_modpack_version(
                            cx,
                            project_title.clone(),
                            ver.clone(),
                            Some(name),
                        );
                    } else if let Some(target) = resolve_install_target(project_type, cx) {
                        modrinth_install::install_project_version(
                            cx,
                            project_title.clone(),
                            ver.clone(),
                            target,
                        );
                    }
                }),
        )
}

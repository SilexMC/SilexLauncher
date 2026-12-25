//! Modrinth 详情页按 Minecraft 版本分组的可折叠版本列表渲染。

use std::collections::HashSet;

use gpui_kit::assets::IconName;
use gpui_kit::component::Disableable as _;
use gpui_kit::component::Icon;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::InputState;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Entity, FontWeight, InteractiveElement, IntoElement, ParentElement, StatefulInteractiveElement,
    Styled, div, px,
};
use rust_i18n::t;
use silex_content::modrinth::{ProjectType, ProjectVersion, VersionType};

use crate::components::{EmptyState, StatusBadge, Tone};
use crate::pages::downloads::community::detail::{card_shell, resolve_install_target};
use crate::state::AppState;
use crate::state::modrinth::{
    VersionMcGroup, actions as modrinth_actions, format_file_size, install as modrinth_install,
    required_dependency_count,
};
use crate::theme::ThemeTokens;

/// 渲染按 MC 版本分组的可折叠版本列表。
pub(super) fn render_version_groups(
    groups: Vec<VersionMcGroup>,
    expanded: &HashSet<String>,
    project_type: ProjectType,
    project_title: String,
    modpack_input: Entity<InputState>,
    installing: bool,
    tokens: ThemeTokens,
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
        let is_open = expanded.contains(&group.mc_version);
        let group_key = group.mc_version.clone();
        let header_title = if group.mc_version.is_empty() {
            t!("downloads.community_other_version").to_string()
        } else {
            format!("Minecraft {}", group.mc_version)
        };
        let chevron = if is_open {
            IconName::ChevronUp
        } else {
            IconName::ChevronDown
        };
        let count = group.versions.len();

        let mut card = card_shell(tokens).overflow_hidden().child(
            div()
                .id(("mr-ver-group", g_idx))
                .w_full()
                .px(px(16.0))
                .py(px(12.0))
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .cursor_pointer()
                .hover(move |s| s.bg(tokens.surface_item_hover))
                .on_click(move |_, _, cx| {
                    let mr = cx.global::<AppState>().modrinth.clone();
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
                                .text_size(px(13.5))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(tokens.text_strong)
                                .child(header_title),
                        )
                        .child(StatusBadge::new(count.to_string())),
                )
                .child(
                    Icon::new(chevron)
                        .size(px(15.0))
                        .text_color(tokens.text_muted),
                ),
        );

        if is_open {
            card = card
                .child(div().h(px(1.0)).w_full().bg(tokens.border_subtle))
                .children(group.versions.into_iter().enumerate().map(|(v_idx, ver)| {
                    render_version_row(
                        (g_idx, v_idx),
                        ver,
                        project_type,
                        project_title.clone(),
                        modpack_input.clone(),
                        installing,
                        tokens,
                    )
                }));
        }

        col = col.child(card);
    }

    col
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
    let (ch_label, ch_tone) = match ver.version_type {
        VersionType::Release => (t!("downloads.channel_release").to_string(), Tone::Success),
        VersionType::Beta => (t!("downloads.channel_beta").to_string(), Tone::Warning),
        VersionType::Alpha => (t!("downloads.channel_alpha").to_string(), Tone::Danger),
        VersionType::Unknown => (ver.version_number.clone(), Tone::Neutral),
    };
    let size_label = ver
        .primary_file()
        .map(|f| format_file_size(f.size))
        .unwrap_or_default();
    let req_deps = required_dependency_count(&ver);
    let loaders: Vec<String> = ver.loaders.iter().take(3).cloned().collect();
    let ver_for_check = ver.clone();
    let ver_for_install = ver.clone();
    let row_id = key.0 * 1000 + key.1;

    div()
        .w_full()
        .px(px(16.0))
        .py(px(11.0))
        .border_b_1()
        .border_color(tokens.border_subtle)
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .gap(px(12.0))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(4.0))
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .flex_wrap()
                        .items_center()
                        .gap(px(6.0))
                        .child(
                            div()
                                .text_size(px(13.5))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(tokens.text_strong)
                                .child(ver.name),
                        )
                        .child(StatusBadge::new(ch_label).tone(ch_tone))
                        .when(req_deps > 0, |row| {
                            row.child(
                                StatusBadge::new(
                                    t!("downloads.dep_required_badge", count = req_deps)
                                        .to_string(),
                                )
                                .tone(Tone::Warning),
                            )
                        }),
                )
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .flex_wrap()
                        .items_center()
                        .gap(px(6.0))
                        .child(
                            div()
                                .text_size(px(12.0))
                                .text_color(tokens.text_muted)
                                .child(ver.version_number),
                        )
                        .children(loaders.into_iter().map(StatusBadge::new))
                        .when(!size_label.is_empty(), |row| {
                            row.child(
                                div()
                                    .text_size(px(12.0))
                                    .text_color(tokens.text_muted)
                                    .child(size_label),
                            )
                        }),
                ),
        )
        .child(
            div()
                .flex_shrink_0()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(8.0))
                .when(project_type != ProjectType::Modpack, |row| {
                    row.child(
                        Button::new(("mr-check-deps", row_id))
                            .label(t!("downloads.dep_check_btn").to_string())
                            .on_click(move |_, _, cx| {
                                if let Some(target) = resolve_install_target(project_type, cx) {
                                    modrinth_actions::plan_version_dependencies(
                                        cx,
                                        ver_for_check.clone(),
                                        target,
                                    );
                                }
                            }),
                    )
                })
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
                                    ver_for_install.clone(),
                                    Some(name),
                                );
                            } else if let Some(target) = resolve_install_target(project_type, cx) {
                                modrinth_install::install_project_version(
                                    cx,
                                    project_title.clone(),
                                    ver_for_install.clone(),
                                    target,
                                );
                            }
                        }),
                ),
        )
}

//! Modrinth 详情页按 Minecraft 版本分组的可折叠版本列表渲染（对齐 `loader_picker` 弹性开合与圆角悬停）。

use std::collections::HashSet;

use gpui_kit::assets::IconName;
use gpui_kit::component::Disableable as _;
use gpui_kit::component::Icon;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::InputState;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Context, Entity, FontWeight, InteractiveElement, IntoElement, ParentElement, SharedString,
    StatefulInteractiveElement, Styled, Window, div, px,
};
use rust_i18n::t;
use silex_content::modrinth::{ProjectType, ProjectVersion, VersionType};

use crate::components::motion::{accordion_progress, cascade_row_entrance};
use crate::components::{EmptyState, StatusBadge, Tone};
use crate::pages::downloads::DownloadsPage;
use crate::pages::downloads::community::detail::{card_shell, resolve_install_target};
use crate::state::AppState;
use crate::state::downloads::community::{
    VersionMcGroup, format_file_size, install as modrinth_install, required_dependency_count,
};
use crate::theme::{LayoutTokens, ThemeTokens};

const ESTIMATED_ROW_HEIGHT_PX: f32 = 66.0;
const DRAWER_MAX_HEIGHT_BUFFER_PX: f32 = 24.0;

/// 渲染按 MC 版本分组的可折叠版本列表（含弹性开合动效与圆角悬停高亮）。
#[allow(clippy::too_many_arguments)]
pub(super) fn render_version_groups(
    groups: Vec<VersionMcGroup>,
    expanded: &HashSet<String>,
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
        let is_open = expanded.contains(&group.mc_version);
        let group_key = group.mc_version.clone();
        let expand_progress = accordion_progress(("mr-ver-anim", g_idx), is_open, window, cx);
        let show_drawer = is_open || expand_progress > 0.01;
        let card_group: SharedString = format!("mr-ver-card-group-{g_idx}").into();

        let header_title = if group.mc_version.is_empty() {
            t!("downloads.community_other_version").to_string()
        } else {
            format!("Minecraft {}", group.mc_version)
        };
        let count = group.versions.len();
        let max_drawer_h =
            (count as f32 * ESTIMATED_ROW_HEIGHT_PX + DRAWER_MAX_HEIGHT_BUFFER_PX).max(120.0);

        let header = render_group_header(
            g_idx,
            group_key,
            header_title,
            count,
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
                .px(px(10.0))
                .pt(px(4.0))
                .pb(px(10.0))
                .flex()
                .flex_col()
                .gap(px(2.0));

            let reveal_key = (g_idx, count, is_open);
            for (v_idx, ver) in group.versions.into_iter().enumerate() {
                let (opacity, offset) =
                    cascade_row_entrance("mr-ver-row", reveal_key, v_idx, 20, 8.0, window, cx);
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

#[allow(clippy::too_many_arguments)]
fn render_group_header(
    g_idx: usize,
    group_key: String,
    header_title: String,
    count: usize,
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
    let actions =
        render_version_row_actions(row_id, ver, project_type, project_title, modpack_input, installing);

    div()
        .id(("mr-ver-row-el", row_id))
        .w_full()
        .px(px(12.0))
        .py(px(9.0))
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
    let req_deps = required_dependency_count(ver);
    let loaders: Vec<String> = ver.loaders.iter().take(3).cloned().collect();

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
                        .child(ver.name.clone()),
                )
                .child(StatusBadge::new(ch_label).tone(ch_tone))
                .when(req_deps > 0, |row| {
                    row.child(
                        StatusBadge::new(
                            t!("downloads.dep_required_badge", count = req_deps).to_string(),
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
                        .child(ver.version_number.clone()),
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

//! Modrinth 详情页安装目标选择器（实例 / 单人世界存档 / 整合包新实例名）。

use gpui_kit::assets::IconName;
use gpui_kit::component::Icon;
use gpui_kit::component::input::Input;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, Context, Entity, FontWeight, InteractiveElement, IntoElement, ParentElement, SharedString,
    StatefulInteractiveElement, Styled, Window, div, px,
};
use rust_i18n::t;
use silex_content::modrinth::ProjectType;

use crate::components::motion::accordion_progress;
use crate::components::{InlineHint, StatusBadge, Tone};
use crate::pages::downloads::DownloadsPage;
use crate::pages::downloads::community::target_picker_worlds::{
    render_target_chip, render_world_row,
};
use crate::state::AppState;
use crate::state::downloads::community::instance_loader_slug;
use crate::state::instances::loader_badge_label;
use crate::state::instances::worlds as worlds_actions;
use crate::theme::{LayoutTokens, ThemeTokens};

type InstanceTargetItem = (String, String, String, Option<String>, Option<&'static str>);

struct TargetPickerSnapshot {
    instances: Vec<InstanceTargetItem>,
    selected_instance_id: Option<String>,
    selected_world: Option<String>,
    worlds: Vec<(String, String)>,
    worlds_loading: bool,
}

fn read_target_picker_snapshot(cx: &App) -> TargetPickerSnapshot {
    let app = cx.global::<AppState>();
    let mr = app.community.read(cx);
    let ver = app.instances.read(cx);
    let ws = app.worlds.read(cx);
    let home_active_id = ver.active_instance().map(|i| i.manifest.id.clone());
    let selected_instance_id = mr
        .target_instance_id
        .clone()
        .filter(|id| ver.instances.iter().any(|i| &i.manifest.id == id))
        .or_else(|| home_active_id.clone());
    let mut instances: Vec<InstanceTargetItem> = ver
        .instances
        .iter()
        .map(|inst| {
            (
                inst.manifest.id.clone(),
                inst.manifest.name.clone(),
                inst.manifest.mc_version.clone(),
                loader_badge_label(&inst.manifest.loader),
                instance_loader_slug(inst.manifest.loader.kind),
            )
        })
        .collect();
    if let Some(ref home_id) = home_active_id
        && let Some(pos) = instances.iter().position(|(id, ..)| id == home_id)
        && pos > 0
    {
        let home_item = instances.remove(pos);
        instances.insert(0, home_item);
    }
    let worlds = ws
        .worlds
        .iter()
        .map(|w| (w.folder_name.clone(), w.level_name.clone()))
        .collect();
    TargetPickerSnapshot {
        instances,
        selected_instance_id,
        selected_world: mr.target_world_folder.clone(),
        worlds,
        worlds_loading: ws.loading,
    }
}

fn format_selected_summary(
    instances: &[InstanceTargetItem],
    selected_id: Option<&str>,
) -> Option<String> {
    let sel_id = selected_id?;
    instances.iter().find_map(|(id, name, mc_ver, loader, _)| {
        if id == sel_id {
            Some(match loader {
                Some(l) => format!("{name} ({mc_ver} / {l})"),
                None => format!("{name} ({mc_ver})"),
            })
        } else {
            None
        }
    })
}

/// 渲染目标安装选择器卡片（支持平滑折叠/展开）。
pub(super) fn render_target_picker(
    page: &DownloadsPage,
    project_type: ProjectType,
    tokens: ThemeTokens,
    window: &mut Window,
    cx: &mut Context<DownloadsPage>,
) -> impl IntoElement + use<> {
    if project_type == ProjectType::Modpack {
        return render_modpack_target(page, tokens).into_any_element();
    }

    let snapshot = read_target_picker_snapshot(cx);
    let open_state = window.use_keyed_state("mr-target-picker-open", cx, |_, _| false);
    let is_open = *open_state.read(cx);
    let expand_progress = accordion_progress("mr-target-picker-anim", is_open, window, cx);
    let show_drawer = is_open || expand_progress > 0.01;
    let selected_summary = format_selected_summary(
        &snapshot.instances,
        snapshot.selected_instance_id.as_deref(),
    );
    let card_group: SharedString = "mr-target-picker-group".into();

    let header = render_picker_header(
        open_state,
        selected_summary,
        snapshot.instances.is_empty(),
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
        .flex()
        .flex_col()
        .child(header);

    if !show_drawer {
        return card.into_any_element();
    }

    let is_datapack = project_type == ProjectType::DataPack;
    let max_drawer_h = if is_datapack { 280.0 } else { 180.0 };
    let drawer_body = render_picker_drawer_body(snapshot, project_type, is_datapack, tokens);
    card = card.child(
        div()
            .w_full()
            .overflow_hidden()
            .max_h(px(max_drawer_h * expand_progress))
            .opacity(expand_progress)
            .child(drawer_body),
    );

    card.into_any_element()
}

fn render_picker_header(
    open_state: Entity<bool>,
    selected_summary: Option<String>,
    instances_empty: bool,
    is_open: bool,
    show_drawer: bool,
    card_group: SharedString,
    tokens: ThemeTokens,
) -> impl IntoElement + use<> {
    div()
        .id("mr-target-picker-header")
        .w_full()
        .px(px(14.0))
        .py(px(11.0))
        .rounded_t(LayoutTokens::radius_card())
        .when(!show_drawer, |d| d.rounded_b(LayoutTokens::radius_card()))
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .gap(px(10.0))
        .cursor_pointer()
        .on_click(move |_, _, cx| {
            open_state.update(cx, |open, cx| {
                *open = !*open;
                cx.notify();
            });
        })
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(10.0))
                .min_w_0()
                .child(
                    div()
                        .text_size(px(13.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(if is_open {
                            tokens.accent
                        } else {
                            tokens.text_strong
                        })
                        .group_hover(card_group.clone(), move |s| s.text_color(tokens.accent))
                        .child(t!("downloads.target_instance_title").to_string()),
                )
                .child(match selected_summary {
                    Some(summary) => StatusBadge::new(summary).tone(Tone::Accent),
                    None if instances_empty => {
                        StatusBadge::new(t!("versions.empty_title").to_string()).tone(Tone::Warning)
                    }
                    None => {
                        StatusBadge::new(t!("downloads.target_select_instance_first").to_string())
                            .tone(Tone::Neutral)
                    }
                }),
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
                        IconName::ChevronDown
                    })
                    .size(px(15.0)),
                ),
        )
}

fn render_picker_drawer_body(
    snapshot: TargetPickerSnapshot,
    project_type: ProjectType,
    is_datapack: bool,
    tokens: ThemeTokens,
) -> impl IntoElement + use<> {
    let mut drawer_body = div()
        .w_full()
        .px(px(14.0))
        .pb(px(14.0))
        .pt(px(10.0))
        .border_t_1()
        .border_color(tokens.border_subtle)
        .flex()
        .flex_col()
        .gap(px(10.0));

    if snapshot.instances.is_empty() {
        return drawer_body.child(InlineHint::new(
            Tone::Warning,
            t!("downloads.target_no_instances").to_string(),
        ));
    }

    drawer_body = drawer_body.child(
        div()
            .w_full()
            .flex()
            .flex_row()
            .flex_wrap()
            .gap(px(8.0))
            .children(snapshot.instances.into_iter().enumerate().map(
                |(idx, (id, name, mc_ver, loader, loader_slug))| {
                    let active = snapshot.selected_instance_id.as_deref() == Some(id.as_str());
                    let label = match loader {
                        Some(l) => format!("{name} ({mc_ver} / {l})"),
                        None => format!("{name} ({mc_ver})"),
                    };
                    render_target_chip(
                        ("mr-target-inst", idx),
                        label,
                        active,
                        tokens,
                        move |_, _, cx| {
                            let mr = cx.global::<AppState>().community.clone();
                            mr.update(cx, |s, cx| {
                                s.select_target_instance_and_regroup(
                                    id.clone(),
                                    project_type,
                                    &mc_ver,
                                    loader_slug,
                                    cx,
                                );
                            });
                            if is_datapack {
                                worlds_actions::refresh_instance_worlds(cx, id.clone());
                            }
                        },
                    )
                },
            )),
    );

    if is_datapack && let Some(inst_id) = snapshot.selected_instance_id {
        drawer_body = drawer_body
            .child(div().h(px(1.0)).w_full().bg(tokens.border_subtle))
            .child(render_world_row(
                inst_id,
                snapshot.worlds,
                snapshot.selected_world.as_deref(),
                snapshot.worlds_loading,
                tokens,
            ));
    }

    drawer_body
}

fn render_modpack_target(page: &DownloadsPage, tokens: ThemeTokens) -> impl IntoElement + use<> {
    div()
        .w_full()
        .p(px(14.0))
        .rounded(LayoutTokens::radius_card())
        .bg(tokens.surface_card)
        .border_1()
        .border_color(tokens.border_card)
        .shadow(tokens.shadow_card())
        .flex()
        .flex_col()
        .gap(px(10.0))
        .child(
            div()
                .text_size(px(13.0))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(tokens.text_strong)
                .child(t!("downloads.modpack_instance_name").to_string()),
        )
        .child(Input::new(&page.modpack_name_input))
        .child(InlineHint::new(
            Tone::Info,
            t!("downloads.modpack_install_hint").to_string(),
        ))
}

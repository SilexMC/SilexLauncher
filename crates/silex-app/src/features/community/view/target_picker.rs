//! Modrinth 社区页内嵌安装目标选择器（实例 / 单人世界存档 / 整合包新实例名）。

mod worlds;

use gpui_kit::assets::IconName;
use gpui_kit::component::Icon;
use gpui_kit::{
    App, Context, Entity, FontWeight, InteractiveElement, IntoElement, ParentElement, SharedString,
    StatefulInteractiveElement, Styled, Window, div, px,
};
use rust_i18n::t;
use silex_content::modrinth::ProjectType;

use crate::features::community::core::actions as modrinth_actions;
use crate::features::community::core::installed::refresh_installed_snapshot;
use crate::features::community::instance_loader_slug;
use crate::features::community::view::CommunityView;
use crate::features::community::view::target_picker::worlds::{
    render_modpack_target_embedded, render_target_chip, render_world_row,
};
use crate::features::instances::core::loader_badge_label;
use crate::features::instances::core::worlds as worlds_actions;
use crate::ui::theme::ThemeTokens;
use crate::ui::widgets::motion::accordion_progress;
use crate::ui::widgets::{InlineHint, StatusBadge, Tone};

/// 目标实例选择器的使用场景（列表页联动筛选 / 详情页重排分组）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum TargetPickerMode {
    List,
    Detail,
}

type InstanceTargetItem = (String, String, String, Option<String>, Option<&'static str>);

struct TargetPickerHeaderInfo {
    selected_summary: Option<String>,
    has_instances: bool,
}

struct TargetPickerSnapshot {
    instances: Vec<InstanceTargetItem>,
    selected_instance_id: Option<String>,
    selected_world: Option<String>,
    worlds: Vec<(String, String)>,
    worlds_loading: bool,
}

fn read_target_picker_header(project_type: ProjectType, cx: &App) -> TargetPickerHeaderInfo {
    let ver = crate::features::instances::InstanceStoreGlobal::entity(cx).read(cx);
    let mr = crate::features::community::CommunityStoreGlobal::entity(cx).read(cx);
    let selected_inst = mr
        .install
        .target_instance_id
        .as_deref()
        .and_then(|id| ver.instances.iter().find(|i| i.manifest.id == id))
        .or_else(|| ver.active_instance());
    let selected_summary = selected_inst.map(|inst| {
        let base = match loader_badge_label(&inst.manifest.loader) {
            Some(l) => format!(
                "{} ({} / {l})",
                inst.manifest.name, inst.manifest.mc_version
            ),
            None => format!("{} ({})", inst.manifest.name, inst.manifest.mc_version),
        };
        if project_type == ProjectType::DataPack
            && let Some(world) = mr.install.target_world_folder.as_deref()
        {
            let ws = crate::features::instances::WorldsStoreGlobal::entity(cx).read(cx);
            let world_label = ws
                .worlds
                .iter()
                .find(|w| w.folder_name == world)
                .map(|w| w.level_name.as_str())
                .unwrap_or(world);
            format!("{base} · {world_label}")
        } else {
            base
        }
    });
    TargetPickerHeaderInfo {
        selected_summary,
        has_instances: !ver.instances.is_empty(),
    }
}

fn read_target_picker_snapshot(project_type: ProjectType, cx: &App) -> TargetPickerSnapshot {
    let ver = crate::features::instances::InstanceStoreGlobal::entity(cx).read(cx);
    let mr = crate::features::community::CommunityStoreGlobal::entity(cx).read(cx);
    let home_active_id = ver.active_instance().map(|i| i.manifest.id.as_str());
    let selected_instance_id = mr
        .install
        .target_instance_id
        .as_deref()
        .filter(|id| ver.instances.iter().any(|i| i.manifest.id == *id))
        .or(home_active_id)
        .map(str::to_owned);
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
    if let Some(home_id) = home_active_id
        && let Some(pos) = instances.iter().position(|(id, ..)| id == home_id)
        && pos > 0
    {
        let home_item = instances.remove(pos);
        instances.insert(0, home_item);
    }
    let (worlds, worlds_loading, selected_world) = if project_type == ProjectType::DataPack {
        let ws = crate::features::instances::WorldsStoreGlobal::entity(cx).read(cx);
        let list = ws
            .worlds
            .iter()
            .map(|w| (w.folder_name.clone(), w.level_name.clone()))
            .collect();
        (list, ws.loading, mr.install.target_world_folder.clone())
    } else {
        (Vec::new(), false, None)
    };
    TargetPickerSnapshot {
        instances,
        selected_instance_id,
        selected_world,
        worlds,
        worlds_loading,
    }
}

/// 渲染内嵌在筛选卡片底部的目标安装选择器（无独立外框，支持平滑折叠/展开）。
pub(super) fn render_target_picker_embedded(
    page: &CommunityView,
    project_type: ProjectType,
    mode: TargetPickerMode,
    tokens: ThemeTokens,
    window: &mut Window,
    cx: &mut Context<CommunityView>,
) -> impl IntoElement + use<> {
    if project_type == ProjectType::Modpack {
        return render_modpack_target_embedded(page, tokens).into_any_element();
    }

    let (open_key, anim_key, group_key, header_id, chip_prefix) = match mode {
        TargetPickerMode::List => (
            "mr-list-target-picker-open",
            "mr-list-target-picker-anim",
            "mr-list-target-picker-group",
            "mr-list-target-picker-header",
            "mr-list-target-inst",
        ),
        TargetPickerMode::Detail => (
            "mr-detail-target-picker-open",
            "mr-detail-target-picker-anim",
            "mr-detail-target-picker-group",
            "mr-detail-target-picker-header",
            "mr-detail-target-inst",
        ),
    };

    let open_state = window.use_keyed_state(open_key, cx, |_, _| false);
    let is_open = *open_state.read(cx);
    let expand_progress = accordion_progress(anim_key, is_open, window, cx);
    let show_drawer = is_open || expand_progress > 0.01;
    let header_info = read_target_picker_header(project_type, cx);
    let card_group = SharedString::new_static(group_key);

    let header = div()
        .id(header_id)
        .w_full()
        .px(px(2.0))
        .py(px(2.0))
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .gap(px(10.0))
        .cursor_pointer()
        .on_click({
            let open_state = open_state.clone();
            move |_, _, cx| {
                open_state.update(cx, |open, cx| {
                    *open = !*open;
                    cx.notify();
                });
            }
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
                        .text_size(px(12.5))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(if is_open {
                            tokens.accent
                        } else {
                            tokens.text_strong
                        })
                        .group_hover(SharedString::new_static(group_key), move |s| {
                            s.text_color(tokens.accent)
                        })
                        .child(t!("downloads.target_instance_title").to_string()),
                )
                .child(match header_info.selected_summary {
                    Some(summary) => StatusBadge::new(summary).tone(Tone::Accent),
                    None if !header_info.has_instances => {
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
                .group_hover(SharedString::new_static(group_key), move |s| {
                    s.text_color(tokens.accent)
                })
                .child(
                    Icon::new(if is_open {
                        IconName::ChevronUp
                    } else {
                        IconName::ChevronDown
                    })
                    .size(px(15.0)),
                ),
        );

    let mut container = div()
        .group(card_group)
        .w_full()
        .flex()
        .flex_col()
        .child(header);

    if !show_drawer {
        return container.into_any_element();
    }

    let snapshot = read_target_picker_snapshot(project_type, cx);

    let is_datapack = project_type == ProjectType::DataPack;
    let max_drawer_h = if is_datapack { 260.0 } else { 160.0 };
    let drawer_body = render_picker_drawer_body(
        snapshot,
        PickerDrawerContext {
            project_type,
            mode,
            chip_prefix,
            open_state,
        },
        tokens,
    );
    container = container.child(
        div()
            .w_full()
            .overflow_hidden()
            .max_h(px(max_drawer_h * expand_progress))
            .opacity(expand_progress)
            .child(drawer_body),
    );

    container.into_any_element()
}

struct PickerDrawerContext {
    project_type: ProjectType,
    mode: TargetPickerMode,
    chip_prefix: &'static str,
    open_state: Entity<bool>,
}

fn render_picker_drawer_body(
    snapshot: TargetPickerSnapshot,
    ctx: PickerDrawerContext,
    tokens: ThemeTokens,
) -> impl IntoElement + use<> {
    let PickerDrawerContext {
        project_type,
        mode,
        chip_prefix,
        open_state,
    } = ctx;
    let is_datapack = project_type == ProjectType::DataPack;
    let mut drawer_body = div()
        .w_full()
        .px(px(2.0))
        .pb(px(2.0))
        .pt(px(10.0))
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
                    let open_state_click = open_state.clone();
                    render_target_chip(
                        (chip_prefix, idx),
                        label,
                        active,
                        tokens,
                        move |_, _, cx| {
                            let mr = crate::features::community::CommunityStoreGlobal::entity(cx);
                            match mode {
                                TargetPickerMode::List => {
                                    mr.update(cx, |s, cx| {
                                        s.select_target_instance_for_list(
                                            id.clone(),
                                            project_type,
                                            &mc_ver,
                                            loader_slug,
                                            cx,
                                        );
                                    });
                                    modrinth_actions::search_projects(cx, true);
                                    if !is_datapack {
                                        open_state_click.update(cx, |open, cx| {
                                            *open = false;
                                            cx.notify();
                                        });
                                    }
                                }
                                TargetPickerMode::Detail => {
                                    mr.update(cx, |s, cx| {
                                        s.select_target_instance_and_regroup(
                                            id.clone(),
                                            project_type,
                                            &mc_ver,
                                            loader_slug,
                                            cx,
                                        );
                                    });
                                    modrinth_actions::ensure_expanded_dependencies_loaded(cx);
                                }
                            }
                            refresh_installed_snapshot(cx, id.clone());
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

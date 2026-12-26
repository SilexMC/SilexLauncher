//! Modrinth 详情页安装目标选择器（实例 / 单人世界存档 / 整合包新实例名）。

use gpui_kit::assets::IconName;
use gpui_kit::component::button::Button;
use gpui_kit::component::input::Input;
use gpui_kit::{
    App, Context, FontWeight, InteractiveElement, IntoElement, ParentElement,
    StatefulInteractiveElement, Styled, Window, div, px,
};
use rust_i18n::t;
use silex_content::modrinth::ProjectType;

use crate::components::{InlineHint, Tone};
use crate::pages::downloads::DownloadsPage;
use crate::state::AppState;
use crate::state::instances::loader_badge_label;
use crate::state::instances::worlds as worlds_actions;
use crate::theme::{LayoutTokens, ThemeTokens};

/// 渲染目标安装选择器卡片。
pub(super) fn render_target_picker(
    page: &DownloadsPage,
    project_type: ProjectType,
    tokens: ThemeTokens,
    cx: &mut Context<DownloadsPage>,
) -> impl IntoElement + use<> {
    if project_type == ProjectType::Modpack {
        return render_modpack_target(page, tokens).into_any_element();
    }

    let (instances, selected_instance_id, selected_world, worlds, worlds_loading) = {
        let app = cx.global::<AppState>();
        let mr = app.community.read(cx);
        let ver = app.instances.read(cx);
        let ws = app.worlds.read(cx);
        let active_id = mr
            .target_instance_id
            .clone()
            .or_else(|| ver.active_instance().map(|i| i.manifest.id.clone()));
        let inst_items: Vec<(String, String, String, Option<String>)> = ver
            .instances
            .iter()
            .map(|inst| {
                (
                    inst.manifest.id.clone(),
                    inst.manifest.name.clone(),
                    inst.manifest.mc_version.clone(),
                    loader_badge_label(&inst.manifest.loader),
                )
            })
            .collect();
        let world_items: Vec<(String, String)> = ws
            .worlds
            .iter()
            .map(|w| (w.folder_name.clone(), w.level_name.clone()))
            .collect();
        (
            inst_items,
            active_id,
            mr.target_world_folder.clone(),
            world_items,
            ws.loading,
        )
    };

    let mut card = div()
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
                .child(t!("downloads.target_instance_title").to_string()),
        );

    if instances.is_empty() {
        return card
            .child(InlineHint::new(
                Tone::Warning,
                t!("downloads.target_no_instances").to_string(),
            ))
            .into_any_element();
    }

    let is_datapack = project_type == ProjectType::DataPack;
    card = card.child(
        div()
            .w_full()
            .flex()
            .flex_row()
            .flex_wrap()
            .gap(px(8.0))
            .children(instances.into_iter().enumerate().map(
                |(idx, (id, name, mc_ver, loader))| {
                    let active = selected_instance_id.as_deref() == Some(id.as_str());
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
                            mr.update(cx, |s, cx| s.set_target_instance(Some(id.clone()), cx));
                            if is_datapack {
                                worlds_actions::refresh_instance_worlds(cx, id.clone());
                            }
                        },
                    )
                },
            )),
    );

    if is_datapack && let Some(inst_id) = selected_instance_id {
        card = card
            .child(div().h(px(1.0)).w_full().bg(tokens.border_subtle))
            .child(render_world_row(
                inst_id,
                worlds,
                selected_world.as_deref(),
                worlds_loading,
                tokens,
            ));
    }

    card.into_any_element()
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

fn render_world_row(
    inst_id: String,
    worlds: Vec<(String, String)>,
    selected_world: Option<&str>,
    loading: bool,
    tokens: ThemeTokens,
) -> impl IntoElement + use<> {
    let selected_owned = selected_world.map(str::to_owned);
    let inst_for_refresh = inst_id;
    let mut section = div().w_full().flex().flex_col().gap(px(8.0)).child(
        div()
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .gap(px(8.0))
            .child(
                div()
                    .text_size(px(12.5))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(tokens.text_secondary)
                    .child(t!("downloads.target_world_title").to_string()),
            )
            .child(
                Button::new("mr-refresh-worlds-btn")
                    .icon(IconName::RefreshCw)
                    .label(t!("common.refresh").to_string())
                    .on_click(move |_, _, cx| {
                        worlds_actions::refresh_instance_worlds(cx, inst_for_refresh.clone());
                    }),
            ),
    );

    if loading {
        section = section.child(
            div()
                .text_size(px(12.0))
                .text_color(tokens.text_muted)
                .child(t!("common.loading").to_string()),
        );
    } else if worlds.is_empty() {
        section = section.child(InlineHint::new(
            Tone::Warning,
            t!("downloads.target_no_worlds").to_string(),
        ));
    } else {
        section = section.child(
            div()
                .w_full()
                .flex()
                .flex_row()
                .flex_wrap()
                .gap(px(8.0))
                .children(
                    worlds
                        .into_iter()
                        .enumerate()
                        .map(|(idx, (folder, level_name))| {
                            let active = selected_owned.as_deref() == Some(folder.as_str());
                            let label = if level_name.trim().is_empty() {
                                folder.clone()
                            } else {
                                level_name
                            };
                            render_target_chip(
                                ("mr-target-world", idx),
                                label,
                                active,
                                tokens,
                                move |_, _, cx| {
                                    let mr = cx.global::<AppState>().community.clone();
                                    mr.update(cx, |s, cx| {
                                        s.set_target_world(Some(folder.clone()), cx);
                                    });
                                },
                            )
                        }),
                ),
        );
    }
    section
}

fn render_target_chip(
    id: (&'static str, usize),
    label: String,
    active: bool,
    tokens: ThemeTokens,
    on_click: impl Fn(&gpui_kit::ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    div()
        .id(id)
        .px(px(11.0))
        .py(px(5.0))
        .rounded(LayoutTokens::radius_sm())
        .bg(if active {
            tokens.accent_soft
        } else {
            tokens.surface_item
        })
        .border_1()
        .border_color(if active {
            tokens.accent.opacity(0.55)
        } else {
            tokens.border_subtle
        })
        .text_size(px(12.5))
        .font_weight(if active {
            FontWeight::SEMIBOLD
        } else {
            FontWeight::NORMAL
        })
        .text_color(if active {
            tokens.accent
        } else {
            tokens.text_primary
        })
        .cursor_pointer()
        .hover(move |s| {
            s.bg(if active {
                tokens.accent_soft
            } else {
                tokens.surface_item_hover
            })
            .border_color(tokens.accent.opacity(0.45))
        })
        .on_click(on_click)
        .child(label)
}

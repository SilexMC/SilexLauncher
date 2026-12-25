//! 实例详情页「世界」标签视图（对接 `WorldsStoreState` NBT 摘要与 QuickPlay 快捷启动）。

use gpui_kit::assets::IconName;
use gpui_kit::component::Icon;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::{
    Context, FontWeight, InteractiveElement, IntoElement, ParentElement, Styled, div, px,
};
use rust_i18n::t;
use silex_core::instance::{InstanceRecord, WorldGameMode, WorldSummary};

use crate::components::{EmptyState, StatusBadge, Tone};
use crate::pages::versions::VersionsPage;
use crate::state::AppState;
use crate::state::worlds::actions as world_actions;
use crate::theme::{LayoutTokens, SilexTheme, ThemeTokens};

/// 渲染「世界」标签（NBT 解析单人存档、QuickPlay 直进与打开存档目录）。
pub(crate) fn render_worlds_tab(
    inst: &InstanceRecord,
    cx: &mut Context<VersionsPage>,
) -> impl IntoElement {
    let tokens = SilexTheme::tokens(cx);
    let worlds = cx.global::<AppState>().worlds.read(cx).worlds.clone();
    let inst_id = inst.manifest.id.clone();
    let refresh_id = inst_id.clone();

    div()
        .flex()
        .flex_col()
        .gap(px(12.0))
        .child(
            div().flex().flex_row().justify_end().child(
                Button::new("inst-worlds-refresh")
                    .label(t!("common.refresh").to_string())
                    .on_click(move |_, _, cx| {
                        world_actions::refresh_instance_worlds(cx, refresh_id.clone());
                    }),
            ),
        )
        .child(if worlds.is_empty() {
            div()
                .w_full()
                .py(px(36.0))
                .rounded(LayoutTokens::radius_card())
                .bg(tokens.surface_card)
                .border_1()
                .border_color(tokens.border_card)
                .child(EmptyState::new(
                    IconName::Globe,
                    t!("versions.worlds_empty").to_string(),
                ))
                .into_any_element()
        } else {
            div()
                .flex()
                .flex_col()
                .gap(px(10.0))
                .children(
                    worlds
                        .into_iter()
                        .enumerate()
                        .map(|(idx, world)| render_world_card(idx, world, inst_id.clone(), tokens)),
                )
                .into_any_element()
        })
}

fn render_world_card(
    idx: usize,
    world: WorldSummary,
    inst_id: String,
    tokens: ThemeTokens,
) -> impl IntoElement {
    let world_path = world.world_dir;
    let folder = world.folder_name;
    let mode_label = match world.game_mode {
        WorldGameMode::Survival if world.hardcore => "Hardcore".to_owned(),
        WorldGameMode::Survival => "Survival".to_owned(),
        WorldGameMode::Creative => "Creative".to_owned(),
        WorldGameMode::Adventure => "Adventure".to_owned(),
        WorldGameMode::Spectator => "Spectator".to_owned(),
        WorldGameMode::Unknown(_) => t!("versions.singleplayer").to_string(),
    };
    let subtitle = match world.version_name {
        Some(ver) => format!("{folder} · MC {ver}"),
        None => folder.clone(),
    };

    div()
        .id(("inst-world-card", idx))
        .w_full()
        .px(px(16.0))
        .py(px(12.0))
        .rounded(LayoutTokens::radius_card())
        .bg(tokens.surface_card)
        .border_1()
        .border_color(tokens.border_card)
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .gap(px(12.0))
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(10.0))
                .child(
                    Icon::new(IconName::Globe)
                        .size(px(18.0))
                        .text_color(tokens.accent),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(2.0))
                        .child(
                            div()
                                .text_size(px(14.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(tokens.text_strong)
                                .child(world.level_name),
                        )
                        .child(
                            div()
                                .text_size(px(11.5))
                                .text_color(tokens.text_muted)
                                .child(subtitle),
                        ),
                )
                .child(StatusBadge::new(mode_label).tone(Tone::Neutral)),
        )
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(8.0))
                .child(
                    Button::new(("inst-world-play", idx))
                        .primary()
                        .icon(IconName::Play)
                        .label(t!("versions.play_now").to_string())
                        .on_click(move |_, _, cx| {
                            world_actions::quick_play_world(cx, inst_id.clone(), folder.clone());
                        }),
                )
                .child(
                    Button::new(("inst-world-open", idx))
                        .icon(IconName::FolderOpen)
                        .label(t!("common.open_folder").to_string())
                        .on_click(move |_, _, _| {
                            AppState::open_folder(&world_path);
                        }),
                ),
        )
}

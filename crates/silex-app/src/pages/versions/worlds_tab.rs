//! 实例详情页「世界」标签视图（扫描 `saves/` 单人存档与快速启动）。

use gpui_kit::assets::IconName;
use gpui_kit::component::Icon;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::{
    Context, FontWeight, InteractiveElement, IntoElement, ParentElement, Styled, div, px,
};
use rust_i18n::t;
use silex_core::instance::InstanceSummary;

use crate::components::{EmptyState, StatusBadge, Tone};
use crate::pages::versions::VersionsPage;
use crate::state::launch as launch_actions;
use crate::state::versions::{WorldEntry, actions};
use crate::state::{AppState, NavRoute};
use crate::theme::{LayoutTokens, SilexTheme, ThemeTokens};

/// 渲染「世界」标签（扫描 `saves/` 单人存档、一键启动与打开存档目录）。
pub(crate) fn render_worlds_tab(
    inst: &InstanceSummary,
    cx: &mut Context<VersionsPage>,
) -> impl IntoElement {
    let tokens = SilexTheme::tokens(cx);
    let worlds = cx
        .global::<AppState>()
        .versions
        .read(cx)
        .detail_worlds
        .clone();
    let refresh_dir = inst.game_dir.clone();
    let inst_id = inst.id.clone();

    div()
        .flex()
        .flex_col()
        .gap(px(12.0))
        .child(
            div().flex().flex_row().justify_end().child(
                Button::new("inst-worlds-refresh")
                    .label(t!("common.refresh").to_string())
                    .on_click(move |_, _, cx| {
                        actions::refresh_detail_assets(cx, refresh_dir.clone());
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
    world: WorldEntry,
    play_id: String,
    tokens: ThemeTokens,
) -> impl IntoElement {
    let world_path = world.path;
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
                        .text_size(px(14.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(tokens.text_strong)
                        .child(world.name),
                )
                .child(
                    StatusBadge::new(t!("versions.singleplayer").to_string()).tone(Tone::Neutral),
                ),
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
                            let v = cx.global::<AppState>().versions.clone();
                            v.update(cx, |s, cx| {
                                s.select_instance(play_id.clone(), cx);
                                s.close_detail(cx);
                            });
                            AppState::set_route(cx, NavRoute::Home);
                            launch_actions::start_launch(cx);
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

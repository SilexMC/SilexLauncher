//! 实例详情页「世界」标签视图（单行搜索栏 + 独立圆角世界卡片列表 + QuickPlay 快捷进入）。

use gpui_kit::assets::IconName;
use gpui_kit::component::Disableable as _;
use gpui_kit::component::Icon;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::Input;
use gpui_kit::{
    Context, FontWeight, InteractiveElement, IntoElement, ObjectFit, ParentElement,
    StatefulInteractiveElement, Styled, StyledImage as _, div, img, px,
};
use rust_i18n::t;
use silex_core::instance::{InstanceRecord, WorldSummary};

use crate::app::AppState;
use crate::features::instances::core::worlds as world_actions;
use crate::features::instances::core::worlds::{
    current_unix_ms, format_last_played_relative, world_game_mode_i18n_key,
};
use crate::features::instances::{InstanceStoreGlobal, InstancesPage, WorldsStoreGlobal};
use crate::ui::theme::{LayoutTokens, SilexTheme, ThemeTokens};
use crate::ui::widgets::{EmptyState, InlineHint, PixelBlock, PixelBlockKind, Tone};

/// 渲染「世界」标签（严格对齐原型：单行搜索+刷新，下方圆角卡片列表）。
pub(crate) fn render_worlds_tab(
    page: &InstancesPage,
    _inst: &InstanceRecord,
    cx: &mut Context<InstancesPage>,
) -> impl IntoElement {
    let tokens = SilexTheme::tokens(cx);
    let query = page
        .search
        .worlds
        .read(cx)
        .value()
        .trim()
        .to_ascii_lowercase();
    let now_ms = current_unix_ms();

    let ws = WorldsStoreGlobal::entity(cx).read(cx);
    let total_worlds = ws.worlds.len();
    let loading = ws.loading;
    let skipped_count = ws.skipped_count;
    let filtered: Vec<(usize, &WorldSummary)> = ws
        .worlds
        .iter()
        .enumerate()
        .filter(|(_, w)| {
            query.is_empty()
                || w.level_name.to_ascii_lowercase().contains(&query)
                || w.folder_name.to_ascii_lowercase().contains(&query)
        })
        .collect();

    let mut container = div()
        .flex()
        .flex_col()
        .gap(px(14.0))
        .child(render_worlds_toolbar(page, loading, tokens));

    if let Some(err) = ws.last_error.as_deref() {
        container = container.child(InlineHint::new(Tone::Danger, err.to_owned()));
    }
    if skipped_count > 0 {
        container = container.child(InlineHint::new(
            Tone::Warning,
            t!("versions.worlds_skipped_hint", count = skipped_count).to_string(),
        ));
    }

    let body = if filtered.is_empty() {
        let message = if loading {
            t!("versions.worlds_scanning").to_string()
        } else if total_worlds > 0 {
            t!("versions.content_empty_filtered").to_string()
        } else {
            t!("versions.worlds_empty").to_string()
        };
        let icon = if loading {
            IconName::RefreshCw
        } else if total_worlds > 0 {
            IconName::Search
        } else {
            IconName::Globe
        };
        div()
            .w_full()
            .py(px(44.0))
            .rounded(LayoutTokens::radius_card())
            .bg(tokens.surface_card)
            .border_1()
            .border_color(tokens.border_card)
            .child(EmptyState::new(icon, message))
            .into_any_element()
    } else {
        div()
            .flex()
            .flex_col()
            .gap(px(10.0))
            .children(
                filtered
                    .into_iter()
                    .map(|(orig_idx, world)| render_world_card(orig_idx, world, now_ms, tokens)),
            )
            .into_any_element()
    };

    container.child(body)
}

fn render_worlds_toolbar(
    page: &InstancesPage,
    loading: bool,
    tokens: ThemeTokens,
) -> impl IntoElement {
    div()
        .w_full()
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .gap(px(12.0))
        .child(
            div()
                .w(px(260.0))
                .h(px(34.0))
                .px(px(11.0))
                .rounded(LayoutTokens::radius_sm())
                .bg(tokens.surface_input)
                .border_1()
                .border_color(tokens.border_card)
                .flex()
                .flex_row()
                .items_center()
                .gap(px(8.0))
                .child(
                    Icon::new(IconName::Search)
                        .size(px(14.0))
                        .text_color(tokens.text_muted),
                )
                .child(
                    div().flex_1().min_w_0().child(
                        Input::new(&page.search.worlds)
                            .appearance(false)
                            .bordered(false)
                            .focus_bordered(false),
                    ),
                ),
        )
        .child(
            Button::new("inst-worlds-refresh")
                .icon(IconName::RefreshCw)
                .label(t!("common.refresh").to_string())
                .disabled(loading)
                .on_click(|_, _, cx| {
                    let id = InstanceStoreGlobal::entity(cx)
                        .read(cx)
                        .editing_instance()
                        .map(|i| i.manifest.id.clone());
                    if let Some(id) = id {
                        world_actions::refresh_instance_worlds(cx, id);
                    }
                }),
        )
}

fn render_world_card(
    orig_idx: usize,
    world: &WorldSummary,
    now_ms: i64,
    tokens: ThemeTokens,
) -> impl IntoElement {
    let time_text = format_last_played_relative(world.last_played_ms, now_ms)
        .unwrap_or_else(|| world.folder_name.clone());
    let mode_text = if world.hardcore {
        t!("versions.world_hardcore").to_string()
    } else {
        t!(world_game_mode_i18n_key(world.game_mode)).to_string()
    };
    let thumbnail = render_world_thumbnail(world.icon_path.as_deref(), &world.folder_name, tokens);

    div()
        .id(("inst-world-card", orig_idx))
        .w_full()
        .px(px(16.0))
        .py(px(14.0))
        .rounded(LayoutTokens::radius_card())
        .bg(tokens.surface_card)
        .border_1()
        .border_color(tokens.border_card)
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .gap(px(16.0))
        .hover(move |s| s.border_color(tokens.border_strong))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(14.0))
                .child(thumbnail)
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(px(3.0))
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(8.0))
                                .child(
                                    div()
                                        .text_size(px(14.0))
                                        .font_weight(FontWeight::BOLD)
                                        .text_color(tokens.text_strong)
                                        .overflow_hidden()
                                        .whitespace_nowrap()
                                        .child(world.level_name.clone()),
                                )
                                .child(
                                    div()
                                        .text_size(px(12.0))
                                        .text_color(tokens.text_muted)
                                        .child(t!("versions.singleplayer").to_string()),
                                ),
                        )
                        .child(
                            div()
                                .text_size(px(12.0))
                                .text_color(tokens.text_muted)
                                .overflow_hidden()
                                .whitespace_nowrap()
                                .child(time_text),
                        ),
                ),
        )
        .child(
            div()
                .w(px(120.0))
                .flex_shrink_0()
                .text_size(px(13.0))
                .text_color(tokens.text_secondary)
                .child(mode_text),
        )
        .child(
            div()
                .flex()
                .flex_row()
                .flex_shrink_0()
                .items_center()
                .gap(px(8.0))
                .child(
                    Button::new(("inst-world-play", orig_idx))
                        .primary()
                        .icon(IconName::Play)
                        .label(t!("versions.play_now").to_string())
                        .on_click(move |_, _, cx| {
                            let target = {
                                let ws = WorldsStoreGlobal::entity(cx).read(cx);
                                ws.active_instance_id.as_ref().and_then(|inst_id| {
                                    ws.worlds
                                        .get(orig_idx)
                                        .map(|w| (inst_id.clone(), w.folder_name.clone()))
                                })
                            };
                            if let Some((inst_id, folder)) = target {
                                world_actions::quick_play_world(cx, &inst_id, folder);
                            }
                        }),
                )
                .child(
                    div()
                        .id(("inst-world-open", orig_idx))
                        .size(px(32.0))
                        .rounded(LayoutTokens::radius_sm())
                        .bg(tokens.surface_item)
                        .border_1()
                        .border_color(tokens.border_subtle)
                        .flex()
                        .items_center()
                        .justify_center()
                        .cursor_pointer()
                        .hover(move |s| s.bg(tokens.surface_item_hover))
                        .on_click(move |_, _, cx| {
                            let ws = WorldsStoreGlobal::entity(cx).read(cx);
                            if let Some(world) = ws.worlds.get(orig_idx) {
                                AppState::open_folder(&world.world_dir);
                            }
                        })
                        .child(
                            Icon::new(IconName::FolderOpen)
                                .size(px(14.0))
                                .text_color(tokens.text_secondary),
                        ),
                ),
        )
}

fn render_world_thumbnail(
    icon_path: Option<&std::path::Path>,
    folder: &str,
    tokens: ThemeTokens,
) -> impl IntoElement + use<> {
    if let Some(icon_path) = icon_path {
        div()
            .size(px(46.0))
            .flex_shrink_0()
            .rounded(LayoutTokens::radius_sm())
            .bg(tokens.surface_item)
            .border_1()
            .border_color(tokens.border_subtle)
            .overflow_hidden()
            .child(
                img(icon_path.to_path_buf())
                    .size(px(46.0))
                    .rounded(LayoutTokens::radius_sm())
                    .object_fit(ObjectFit::Cover),
            )
            .into_any_element()
    } else {
        PixelBlock::new(PixelBlockKind::from_seed(folder), 46.0)
            .rounded(LayoutTokens::radius_sm())
            .into_any_element()
    }
}

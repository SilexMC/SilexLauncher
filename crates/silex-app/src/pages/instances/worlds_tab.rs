//! 实例详情页「世界」标签视图（NBT 摘要、缩略图、跳过提示与 QuickPlay 快捷启动）。

use gpui_kit::assets::IconName;
use gpui_kit::component::Disableable as _;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::{
    Context, FontWeight, InteractiveElement, IntoElement, ObjectFit, ParentElement, Styled,
    StyledImage as _, div, img, px,
};
use rust_i18n::t;
use silex_core::instance::{InstanceRecord, WorldSummary};

use crate::components::{EmptyState, InlineHint, PixelBlock, PixelBlockKind, StatusBadge, Tone};
use crate::pages::instances::InstancesPage;
use crate::state::AppState;
use crate::state::instances::worlds as world_actions;
use crate::state::instances::worlds::{
    current_unix_ms, format_last_played_relative, world_difficulty_i18n_key,
    world_game_mode_i18n_key,
};
use crate::theme::{LayoutTokens, SilexTheme, ThemeTokens};

/// 渲染「世界」标签（单人存档缩略图、游戏模式、难度、最后游玩时间与 QuickPlay 直进）。
pub(crate) fn render_worlds_tab(
    inst: &InstanceRecord,
    cx: &mut Context<InstancesPage>,
) -> impl IntoElement {
    let tokens = SilexTheme::tokens(cx);
    let (worlds, skipped_count, loading, last_error) = {
        let ws = cx.global::<AppState>().worlds.read(cx);
        (
            ws.worlds.clone(),
            ws.skipped_count,
            ws.loading,
            ws.last_error.clone(),
        )
    };
    let inst_id = inst.manifest.id.clone();
    let refresh_id = inst_id.clone();
    let saves_dir = inst.saves_dir();
    let now_ms = current_unix_ms();

    let mut container = div()
        .flex()
        .flex_col()
        .gap(px(12.0))
        .child(render_worlds_header(
            worlds.len(),
            saves_dir,
            refresh_id,
            loading,
            tokens,
        ));

    if let Some(err) = last_error {
        container = container.child(InlineHint::new(Tone::Danger, err));
    }
    if skipped_count > 0 {
        container = container.child(InlineHint::new(
            Tone::Warning,
            t!("versions.worlds_skipped_hint", count = skipped_count).to_string(),
        ));
    }

    let body =
        if worlds.is_empty() {
            let message = if loading {
                t!("versions.worlds_scanning").to_string()
            } else {
                t!("versions.worlds_empty").to_string()
            };
            let icon = if loading {
                IconName::RefreshCw
            } else {
                IconName::Globe
            };
            div()
                .w_full()
                .py(px(36.0))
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
                .children(worlds.into_iter().enumerate().map(|(idx, world)| {
                    render_world_card(idx, world, inst_id.clone(), now_ms, tokens)
                }))
                .into_any_element()
        };

    container.child(body)
}

fn render_worlds_header(
    world_count: usize,
    saves_dir: std::path::PathBuf,
    refresh_id: String,
    loading: bool,
    tokens: ThemeTokens,
) -> impl IntoElement {
    div()
        .flex()
        .flex_row()
        .flex_wrap()
        .items_center()
        .justify_between()
        .gap(px(10.0))
        .child(
            div()
                .text_size(px(12.5))
                .font_weight(FontWeight::MEDIUM)
                .text_color(tokens.text_secondary)
                .child(t!("versions.worlds_count", count = world_count).to_string()),
        )
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(8.0))
                .child(
                    Button::new("inst-worlds-open-saves")
                        .icon(IconName::FolderOpen)
                        .label(t!("versions.worlds_open_saves").to_string())
                        .on_click(move |_, _, _| AppState::open_folder(&saves_dir)),
                )
                .child(
                    Button::new("inst-worlds-refresh")
                        .icon(IconName::RefreshCw)
                        .label(t!("common.refresh").to_string())
                        .disabled(loading)
                        .on_click(move |_, _, cx| {
                            world_actions::refresh_instance_worlds(cx, refresh_id.clone());
                        }),
                ),
        )
}

fn render_world_card(
    idx: usize,
    world: WorldSummary,
    inst_id: String,
    now_ms: i64,
    tokens: ThemeTokens,
) -> impl IntoElement {
    let subtitle = format_world_subtitle(&world, now_ms);
    let info = render_world_info(&world, subtitle, tokens);
    let thumbnail = render_world_thumbnail(world.icon_path, &world.folder_name, tokens);
    let world_path = world.world_dir;
    let folder = world.folder_name;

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
                .flex_1()
                .min_w_0()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(12.0))
                .child(thumbnail)
                .child(info),
        )
        .child(
            div()
                .flex()
                .flex_row()
                .flex_shrink_0()
                .items_center()
                .gap(px(8.0))
                .child(
                    Button::new(("inst-world-play", idx))
                        .primary()
                        .icon(IconName::Play)
                        .label(t!("versions.world_quick_play").to_string())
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

fn format_world_subtitle(world: &WorldSummary, now_ms: i64) -> String {
    let mut parts = vec![world.folder_name.clone()];
    if let Some(ver) = &world.version_name {
        if world.is_snapshot {
            parts.push(format!("MC {ver} ({})", t!("versions.world_snapshot")));
        } else {
            parts.push(format!("MC {ver}"));
        }
    }
    if let Some(played) = format_last_played_relative(world.last_played_ms, now_ms) {
        parts.push(played);
    }
    parts.join(" · ")
}

fn render_world_thumbnail(
    icon_path: Option<std::path::PathBuf>,
    folder: &str,
    tokens: ThemeTokens,
) -> impl IntoElement + use<> {
    if let Some(icon_path) = icon_path {
        div()
            .size(px(56.0))
            .flex_shrink_0()
            .rounded(LayoutTokens::radius_sm())
            .bg(tokens.surface_item)
            .border_1()
            .border_color(tokens.border_subtle)
            .overflow_hidden()
            .child(
                img(icon_path)
                    .size(px(56.0))
                    .rounded(LayoutTokens::radius_sm())
                    .object_fit(ObjectFit::Cover),
            )
            .into_any_element()
    } else {
        PixelBlock::new(PixelBlockKind::from_seed(folder), 56.0)
            .rounded(LayoutTokens::radius_sm())
            .into_any_element()
    }
}

fn render_world_info(
    world: &WorldSummary,
    subtitle: String,
    tokens: ThemeTokens,
) -> impl IntoElement + use<> {
    let mode_text = t!(world_game_mode_i18n_key(world.game_mode)).to_string();
    let mode_tone = if world.hardcore {
        Tone::Danger
    } else {
        Tone::Accent
    };

    let mut title_row = div()
        .flex()
        .flex_row()
        .flex_wrap()
        .items_center()
        .gap(px(6.0))
        .child(
            div()
                .text_size(px(14.0))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(tokens.text_strong)
                .child(world.level_name.clone()),
        )
        .child(StatusBadge::new(mode_text).tone(mode_tone));

    if world.hardcore {
        title_row = title_row
            .child(StatusBadge::new(t!("versions.world_hardcore").to_string()).tone(Tone::Danger));
    }
    if world.allow_commands {
        title_row = title_row
            .child(StatusBadge::new(t!("versions.world_cheats").to_string()).tone(Tone::Warning));
    }
    if let Some(diff_key) = world.difficulty.and_then(world_difficulty_i18n_key) {
        title_row = title_row.child(StatusBadge::new(t!(diff_key).to_string()).tone(Tone::Neutral));
    }

    div()
        .flex()
        .flex_col()
        .min_w_0()
        .gap(px(4.0))
        .child(title_row)
        .child(
            div()
                .text_size(px(11.5))
                .text_color(tokens.text_muted)
                .overflow_hidden()
                .child(subtitle),
        )
}

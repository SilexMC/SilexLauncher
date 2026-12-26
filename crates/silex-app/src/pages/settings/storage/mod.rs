//! 设置页「全局资源库」占用统计、孤儿垃圾回收与远程资源缓存管理卡片。

mod tasks;

pub(crate) use tasks::{
    clear_remote_cache, refresh_remote_cache_stats, spawn_remote_cache_stats_task,
};

use std::path::PathBuf;

use gpui_kit::assets::IconName;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::Disableable as _;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, ClickEvent, Context, FontWeight, IntoElement, ParentElement, SharedString, Styled, Window,
    div, px,
};
use rust_i18n::t;
use silex_content::cache::DEFAULT_MAX_CACHE_BYTES;

use crate::pages::settings::SettingsPage;
use crate::pages::settings::general::{readonly_path_box, section_card_shell};
use crate::state::AppState;
use crate::state::downloads::community::format_file_size;
use crate::state::instances::resources::maintenance as res_maintenance;
use crate::theme::{LayoutTokens, SilexTheme, ThemeTokens};

/// 渲染 `resources/blobs/` 占用统计与一键清理孤儿资源卡片。
pub(crate) fn render_resource_library_card(cx: &mut Context<SettingsPage>) -> impl IntoElement {
    let tokens = SilexTheme::tokens(cx);
    let mono = cx.theme().mono_font_family.clone();
    let (blobs_dir, stats, loading, gc_running) = {
        let app = cx.global::<AppState>();
        let blobs_dir = app.config.storage_layout().resources_blobs_dir();
        let res = app.resources.read(cx);
        (
            blobs_dir,
            res.library_stats.clone(),
            res.library_stats_loading,
            res.gc_running,
        )
    };
    let open_blobs_dir = blobs_dir.clone();

    let (total_val, total_sub, ref_val, orphan_val, orphan_sub) = match stats {
        Some(st) => (
            format_file_size(st.total_bytes),
            t!("settings.storage_blobs_count", count = st.total_blobs).to_string(),
            st.referenced_blobs.to_string(),
            st.orphan_blobs.to_string(),
            t!(
                "settings.storage_reclaimable",
                size = format_file_size(st.orphan_bytes)
            )
            .to_string(),
        ),
        None if loading => (
            "...".to_owned(),
            t!("settings.storage_scanning").to_string(),
            "...".to_owned(),
            "...".to_owned(),
            t!("settings.storage_scanning").to_string(),
        ),
        None => (
            "--".to_owned(),
            t!("settings.storage_not_loaded").to_string(),
            "--".to_owned(),
            "--".to_owned(),
            t!("settings.storage_not_loaded").to_string(),
        ),
    };

    section_card_shell(tokens)
        .child(storage_card_header(
            t!("settings.storage_title").to_string(),
            t!("settings.storage_desc").to_string(),
            "set-open-blobs-dir",
            Some(open_blobs_dir),
            tokens,
        ))
        .child(readonly_path_box(
            blobs_dir.display().to_string(),
            mono.clone(),
            tokens,
        ))
        .child(storage_stats_row(
            [
                (
                    t!("settings.storage_total_usage").to_string(),
                    total_val,
                    total_sub,
                ),
                (
                    t!("settings.storage_referenced").to_string(),
                    ref_val,
                    t!("settings.storage_referenced_hint").to_string(),
                ),
                (
                    t!("settings.storage_orphans").to_string(),
                    orphan_val,
                    orphan_sub,
                ),
            ],
            mono,
            tokens,
        ))
        .child(storage_actions_bar(
            "set-storage-refresh",
            loading,
            if loading {
                t!("settings.storage_scanning").to_string()
            } else {
                t!("settings.storage_refresh").to_string()
            },
            |_, _, cx| res_maintenance::refresh_library_stats(cx),
            "set-storage-gc",
            gc_running,
            if gc_running {
                t!("versions.content_cleaning_orphans").to_string()
            } else {
                t!("settings.storage_clean_orphans").to_string()
            },
            |_, _, cx| res_maintenance::run_garbage_collection(cx),
        ))
}

/// 渲染远程元数据与图标缓存（`remote_cache.db` + `images/`）统计与一键清空卡片。
pub(crate) fn render_remote_cache_card(
    page: &SettingsPage,
    cx: &mut Context<SettingsPage>,
) -> impl IntoElement {
    let tokens = SilexTheme::tokens(cx);
    let mono = cx.theme().mono_font_family.clone();
    let page_refresh = cx.entity();
    let page_clear = cx.entity();
    let (cache_dir, max_bytes, available) = {
        let app = cx.global::<AppState>();
        let remote_cache = app.remote_cache();
        let cache_dir = app.paths.as_ref().map(|p| p.cache_dir.clone()).or_else(|| {
            remote_cache
                .as_ref()
                .and_then(|c| c.images_dir().parent().map(PathBuf::from))
        });
        let max_bytes = remote_cache
            .as_ref()
            .map_or(DEFAULT_MAX_CACHE_BYTES, |c| c.max_bytes());
        (cache_dir, max_bytes, remote_cache.is_some())
    };

    let loading = page.remote_cache_loading;
    let clearing = page.remote_cache_clearing;

    let (total_val, total_sub, meta_val, meta_sub, img_val, img_sub) = if !available {
        let unavailable = t!("settings.remote_cache_unavailable").to_string();
        (
            "--".to_owned(),
            unavailable.clone(),
            "--".to_owned(),
            unavailable.clone(),
            "--".to_owned(),
            unavailable,
        )
    } else {
        match &page.remote_cache_stats {
            Some(st) => (
                format_file_size(st.total_bytes),
                t!(
                    "settings.remote_cache_budget",
                    limit = format_file_size(max_bytes)
                )
                .to_string(),
                format_file_size(st.metadata_bytes),
                t!(
                    "settings.remote_cache_metadata_count",
                    count = st.metadata_count
                )
                .to_string(),
                format_file_size(st.image_bytes),
                t!("settings.remote_cache_images_count", count = st.image_count).to_string(),
            ),
            None if loading => {
                let scanning = t!("settings.storage_scanning").to_string();
                (
                    "...".to_owned(),
                    scanning.clone(),
                    "...".to_owned(),
                    scanning.clone(),
                    "...".to_owned(),
                    scanning,
                )
            }
            None => {
                let not_loaded = t!("settings.storage_not_loaded").to_string();
                (
                    "--".to_owned(),
                    not_loaded.clone(),
                    "--".to_owned(),
                    not_loaded.clone(),
                    "--".to_owned(),
                    not_loaded,
                )
            }
        }
    };

    section_card_shell(tokens)
        .child(storage_card_header(
            t!("settings.remote_cache_title").to_string(),
            t!("settings.remote_cache_desc").to_string(),
            "set-open-remote-cache-dir",
            cache_dir.clone(),
            tokens,
        ))
        .when_some(cache_dir, |card, dir| {
            card.child(readonly_path_box(
                dir.display().to_string(),
                mono.clone(),
                tokens,
            ))
        })
        .child(storage_stats_row(
            [
                (
                    t!("settings.remote_cache_total_usage").to_string(),
                    total_val,
                    total_sub,
                ),
                (
                    t!("settings.remote_cache_metadata").to_string(),
                    meta_val,
                    meta_sub,
                ),
                (
                    t!("settings.remote_cache_images").to_string(),
                    img_val,
                    img_sub,
                ),
            ],
            mono,
            tokens,
        ))
        .child(storage_actions_bar(
            "set-remote-cache-refresh",
            !available || loading || clearing,
            if loading {
                t!("settings.storage_scanning").to_string()
            } else {
                t!("settings.storage_refresh").to_string()
            },
            move |_, _, cx| refresh_remote_cache_stats(page_refresh.clone(), cx),
            "set-remote-cache-clear",
            !available || clearing,
            if clearing {
                t!("settings.remote_cache_clearing").to_string()
            } else {
                t!("settings.remote_cache_clear").to_string()
            },
            move |_, _, cx| clear_remote_cache(page_clear.clone(), cx),
        ))
}

/// 渲染存储/缓存卡片通用头部标题与可选的打开目录按钮。
fn storage_card_header(
    title: String,
    desc: String,
    open_btn_id: &'static str,
    open_dir: Option<PathBuf>,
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
                .flex()
                .flex_col()
                .gap(px(2.0))
                .child(
                    div()
                        .text_size(px(13.5))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(tokens.text_primary)
                        .child(title),
                )
                .child(
                    div()
                        .text_size(px(12.0))
                        .text_color(tokens.text_muted)
                        .child(desc),
                ),
        )
        .when_some(open_dir, |row, dir| {
            row.child(
                Button::new(open_btn_id)
                    .icon(IconName::FolderOpen)
                    .label(t!("common.open_folder").to_string())
                    .on_click(move |_, _, _| AppState::open_folder(&dir)),
            )
        })
}

/// 渲染三联统计指标卡行。
fn storage_stats_row(
    tiles: [(String, String, String); 3],
    mono: SharedString,
    tokens: ThemeTokens,
) -> impl IntoElement {
    div().w_full().flex().flex_row().gap(px(10.0)).children(
        tiles
            .into_iter()
            .map(|(label, val, sub)| stat_tile(label, val, sub, mono.clone(), tokens)),
    )
}

/// 渲染刷新统计与清理操作按钮栏。
#[allow(clippy::too_many_arguments)]
fn storage_actions_bar(
    refresh_id: &'static str,
    refresh_disabled: bool,
    refresh_label: String,
    on_refresh: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    action_id: &'static str,
    action_disabled: bool,
    action_label: String,
    on_action: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    div()
        .w_full()
        .flex()
        .flex_row()
        .items_center()
        .justify_end()
        .gap(px(8.0))
        .child(
            Button::new(refresh_id)
                .disabled(refresh_disabled)
                .icon(IconName::RefreshCw)
                .label(refresh_label)
                .on_click(on_refresh),
        )
        .child(
            Button::new(action_id)
                .primary()
                .disabled(action_disabled)
                .icon(IconName::Trash)
                .label(action_label)
                .on_click(on_action),
        )
}

fn stat_tile(
    label: String,
    value: String,
    sub: String,
    mono: SharedString,
    tokens: ThemeTokens,
) -> impl IntoElement {
    div()
        .flex_1()
        .min_w_0()
        .px(px(12.0))
        .py(px(10.0))
        .rounded(LayoutTokens::radius_sm())
        .bg(tokens.surface_item)
        .border_1()
        .border_color(tokens.border_subtle)
        .flex()
        .flex_col()
        .gap(px(4.0))
        .child(
            div()
                .text_size(px(11.5))
                .text_color(tokens.text_muted)
                .child(label),
        )
        .child(
            div()
                .font_family(mono)
                .text_size(px(16.0))
                .font_weight(FontWeight::BOLD)
                .text_color(tokens.text_strong)
                .child(value),
        )
        .child(
            div()
                .text_size(px(11.0))
                .text_color(tokens.text_secondary)
                .child(sub),
        )
}

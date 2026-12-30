//! 设置页「全局资源库」占用统计、孤儿垃圾回收与远程资源缓存管理卡片。

mod remote_cache;
mod tasks;

pub(in crate::features::settings) use remote_cache::render_remote_cache_card;
pub(in crate::features::settings) use tasks::{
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

use crate::app::AppState;
use crate::features::instances::resources::maintenance as res_maintenance;
use crate::features::settings::SettingsPage;
use crate::features::settings::general::{readonly_path_box, section_card_shell};
use crate::ui::format::format_file_size;
use crate::ui::theme::{LayoutTokens, SilexTheme, ThemeTokens};

/// 渲染 `resources/blobs/` 占用统计与一键清理孤儿资源卡片。
pub(in crate::features::settings) fn render_resource_library_card(
    cx: &mut Context<SettingsPage>,
) -> impl IntoElement {
    let tokens = SilexTheme::tokens(cx);
    let mono = cx.theme().mono_font_family.clone();
    let blobs_dir = cx
        .global::<AppState>()
        .config
        .storage_layout()
        .resources_blobs_dir();
    let blobs_dir_display = blobs_dir.display().to_string();

    let (loading, gc_running, total_val, total_sub, ref_val, ref_sub, orphan_val, orphan_sub): (
        bool,
        bool,
        SharedString,
        SharedString,
        SharedString,
        SharedString,
        SharedString,
        SharedString,
    ) = {
        let res_entity = crate::features::instances::ResourcesStoreGlobal::entity(cx);
        let res = res_entity.read(cx);
        let loading = res.library.stats_loading;
        let gc_running = res.maintenance.gc_running;
        let vals = match &res.library.stats {
            Some(st) => (
                format_file_size(st.total_bytes).into(),
                t!("settings.storage_blobs_count", count = st.total_blobs)
                    .to_string()
                    .into(),
                st.referenced_blobs.to_string().into(),
                if st.snapshot_only_blobs > 0 {
                    t!(
                        "settings.storage_referenced_with_snapshots",
                        count = st.snapshot_only_blobs,
                        size = format_file_size(st.snapshot_only_bytes)
                    )
                    .to_string()
                    .into()
                } else {
                    t!("settings.storage_referenced_hint").to_string().into()
                },
                st.orphan_blobs.to_string().into(),
                t!(
                    "settings.storage_reclaimable",
                    size = format_file_size(st.orphan_bytes)
                )
                .to_string()
                .into(),
            ),
            None if loading => {
                let scanning: SharedString = t!("settings.storage_scanning").to_string().into();
                (
                    SharedString::new_static("..."),
                    scanning.clone(),
                    SharedString::new_static("..."),
                    t!("settings.storage_referenced_hint").to_string().into(),
                    SharedString::new_static("..."),
                    scanning,
                )
            }
            None => {
                let not_loaded: SharedString = t!("settings.storage_not_loaded").to_string().into();
                (
                    SharedString::new_static("--"),
                    not_loaded.clone(),
                    SharedString::new_static("--"),
                    t!("settings.storage_referenced_hint").to_string().into(),
                    SharedString::new_static("--"),
                    not_loaded,
                )
            }
        };
        (
            loading, gc_running, vals.0, vals.1, vals.2, vals.3, vals.4, vals.5,
        )
    };

    section_card_shell(tokens)
        .child(storage_card_header(
            t!("settings.storage_title").to_string(),
            t!("settings.storage_desc").to_string(),
            "set-open-blobs-dir",
            Some(blobs_dir),
            tokens,
        ))
        .child(readonly_path_box(blobs_dir_display, mono.clone(), tokens))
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
                    ref_sub,
                ),
                (
                    t!("settings.storage_orphans").to_string(),
                    orphan_val,
                    orphan_sub,
                ),
            ],
            &mono,
            tokens,
        ))
        .child(storage_actions_bar(
            StorageActionButton::new(
                "set-storage-refresh",
                loading,
                if loading {
                    t!("settings.storage_scanning").to_string()
                } else {
                    t!("settings.storage_refresh").to_string()
                },
                |_, _, cx| res_maintenance::refresh_library_stats(cx),
            ),
            StorageActionButton::new(
                "set-storage-gc",
                gc_running,
                if gc_running {
                    t!("versions.content_cleaning_orphans").to_string()
                } else {
                    t!("settings.storage_clean_orphans").to_string()
                },
                |_, _, cx| res_maintenance::run_garbage_collection(cx),
            ),
        ))
}

/// 渲染存储/缓存卡片通用头部标题与可选的打开目录按钮。
pub(super) fn storage_card_header(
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
pub(super) fn storage_stats_row(
    tiles: [(String, SharedString, SharedString); 3],
    mono: &SharedString,
    tokens: ThemeTokens,
) -> impl IntoElement {
    div().w_full().flex().flex_row().gap(px(10.0)).children(
        tiles
            .into_iter()
            .map(|(label, val, sub)| stat_tile(label, val, sub, mono.clone(), tokens)),
    )
}

type StorageClickHandler = Box<dyn Fn(&ClickEvent, &mut Window, &mut App) + 'static>;

/// 存储操作栏单个按钮的展示与回调配置。
pub(super) struct StorageActionButton {
    id: &'static str,
    disabled: bool,
    label: String,
    on_click: StorageClickHandler,
}

impl StorageActionButton {
    pub(super) fn new<F>(id: &'static str, disabled: bool, label: String, on_click: F) -> Self
    where
        F: Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    {
        Self {
            id,
            disabled,
            label,
            on_click: Box::new(on_click),
        }
    }
}

/// 渲染刷新统计与清理操作按钮栏。
pub(super) fn storage_actions_bar(
    refresh: StorageActionButton,
    action: StorageActionButton,
) -> impl IntoElement {
    div()
        .w_full()
        .flex()
        .flex_row()
        .items_center()
        .justify_end()
        .gap(px(8.0))
        .child(
            Button::new(refresh.id)
                .disabled(refresh.disabled)
                .icon(IconName::RefreshCw)
                .label(refresh.label)
                .on_click(refresh.on_click),
        )
        .child(
            Button::new(action.id)
                .primary()
                .disabled(action.disabled)
                .icon(IconName::Trash)
                .label(action.label)
                .on_click(action.on_click),
        )
}

fn stat_tile(
    label: String,
    value: SharedString,
    sub: SharedString,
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

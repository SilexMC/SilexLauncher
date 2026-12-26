//! 设置页「全局资源库」占用统计与一键孤儿垃圾回收卡片。

use std::path::PathBuf;

use gpui_kit::assets::IconName;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::Disableable as _;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::{Context, FontWeight, IntoElement, ParentElement, SharedString, Styled, div, px};
use rust_i18n::t;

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
        .child(render_storage_header(open_blobs_dir, tokens))
        .child(readonly_path_box(
            blobs_dir.display().to_string(),
            mono.clone(),
            tokens,
        ))
        .child(render_storage_stats_row(
            total_val, total_sub, ref_val, orphan_val, orphan_sub, mono, tokens,
        ))
        .child(render_storage_actions(loading, gc_running))
}

/// 渲染资源库卡片头部标题与打开目录按钮。
fn render_storage_header(open_blobs_dir: PathBuf, tokens: ThemeTokens) -> impl IntoElement {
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
                        .child(t!("settings.storage_title").to_string()),
                )
                .child(
                    div()
                        .text_size(px(12.0))
                        .text_color(tokens.text_muted)
                        .child(t!("settings.storage_desc").to_string()),
                ),
        )
        .child(
            Button::new("set-open-blobs-dir")
                .icon(IconName::FolderOpen)
                .label(t!("common.open_folder").to_string())
                .on_click(move |_, _, _| AppState::open_folder(&open_blobs_dir)),
        )
}

/// 渲染总占用、引用中与孤儿文件三联指标卡。
fn render_storage_stats_row(
    total_val: String,
    total_sub: String,
    ref_val: String,
    orphan_val: String,
    orphan_sub: String,
    mono: SharedString,
    tokens: ThemeTokens,
) -> impl IntoElement {
    div()
        .w_full()
        .flex()
        .flex_row()
        .gap(px(10.0))
        .child(stat_tile(
            t!("settings.storage_total_usage").to_string(),
            total_val,
            total_sub,
            mono.clone(),
            tokens,
        ))
        .child(stat_tile(
            t!("settings.storage_referenced").to_string(),
            ref_val,
            t!("settings.storage_referenced_hint").to_string(),
            mono.clone(),
            tokens,
        ))
        .child(stat_tile(
            t!("settings.storage_orphans").to_string(),
            orphan_val,
            orphan_sub,
            mono,
            tokens,
        ))
}

/// 渲染刷新统计与一键清理孤儿资源操作按钮栏。
fn render_storage_actions(loading: bool, gc_running: bool) -> impl IntoElement {
    div()
        .w_full()
        .flex()
        .flex_row()
        .items_center()
        .justify_end()
        .gap(px(8.0))
        .child(
            Button::new("set-storage-refresh")
                .disabled(loading)
                .icon(IconName::RefreshCw)
                .label(if loading {
                    t!("settings.storage_scanning").to_string()
                } else {
                    t!("settings.storage_refresh").to_string()
                })
                .on_click(|_, _, cx| res_maintenance::refresh_library_stats(cx)),
        )
        .child(
            Button::new("set-storage-gc")
                .primary()
                .disabled(gc_running)
                .icon(IconName::Trash)
                .label(if gc_running {
                    t!("versions.content_cleaning_orphans").to_string()
                } else {
                    t!("settings.storage_clean_orphans").to_string()
                })
                .on_click(|_, _, cx| res_maintenance::run_garbage_collection(cx)),
        )
}

fn stat_tile(
    label: String,
    value: String,
    sub: String,
    mono: gpui_kit::SharedString,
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

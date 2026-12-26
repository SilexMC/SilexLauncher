//! 设置页「全局资源库」占用统计、孤儿垃圾回收与远程资源缓存管理卡片。

use std::path::PathBuf;

use gpui_kit::assets::IconName;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::Disableable as _;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, AsyncApp, Context, Entity, FontWeight, IntoElement, ParentElement, SharedString, Styled,
    div, px,
};
use rust_i18n::t;
use silex_content::cache::DEFAULT_MAX_CACHE_BYTES;

use crate::pages::settings::SettingsPage;
use crate::pages::settings::general::{readonly_path_box, section_card_shell};
use crate::runtime::TokioRuntime;
use crate::state::downloads::community::format_file_size;
use crate::state::instances::resources::maintenance as res_maintenance;
use crate::state::{AppState, ToastKind};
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

/// 渲染远程元数据与图标缓存（`remote_cache.db` + `images/`）统计与一键清空卡片。
pub(crate) fn render_remote_cache_card(
    page: &SettingsPage,
    cx: &mut Context<SettingsPage>,
) -> impl IntoElement {
    let tokens = SilexTheme::tokens(cx);
    let mono = cx.theme().mono_font_family.clone();
    let page_entity = cx.entity();
    let (cache_dir, max_bytes, available) = {
        let app = cx.global::<AppState>();
        let remote_cache = app.remote_cache();
        let cache_dir = app
            .paths
            .as_ref()
            .map(|p| p.cache_dir.clone())
            .or_else(|| {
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
        .child(render_remote_cache_header(cache_dir.clone(), tokens))
        .when_some(cache_dir, |card, dir| {
            card.child(readonly_path_box(
                dir.display().to_string(),
                mono.clone(),
                tokens,
            ))
        })
        .child(render_remote_cache_stats_row(
            total_val, total_sub, meta_val, meta_sub, img_val, img_sub, mono, tokens,
        ))
        .child(render_remote_cache_actions(
            page_entity,
            available,
            loading,
            clearing,
        ))
}

/// 渲染远程资源缓存卡片头部标题与打开目录按钮。
fn render_remote_cache_header(
    open_cache_dir: Option<PathBuf>,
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
                        .child(t!("settings.remote_cache_title").to_string()),
                )
                .child(
                    div()
                        .text_size(px(12.0))
                        .text_color(tokens.text_muted)
                        .child(t!("settings.remote_cache_desc").to_string()),
                ),
        )
        .when_some(open_cache_dir, |row, dir| {
            row.child(
                Button::new("set-open-remote-cache-dir")
                    .icon(IconName::FolderOpen)
                    .label(t!("common.open_folder").to_string())
                    .on_click(move |_, _, _| AppState::open_folder(&dir)),
            )
        })
}

/// 渲染远程缓存总占用、元数据索引与图标缓存三联指标卡。
#[allow(clippy::too_many_arguments)]
fn render_remote_cache_stats_row(
    total_val: String,
    total_sub: String,
    meta_val: String,
    meta_sub: String,
    img_val: String,
    img_sub: String,
    mono: SharedString,
    tokens: ThemeTokens,
) -> impl IntoElement {
    div()
        .w_full()
        .flex()
        .flex_row()
        .gap(px(10.0))
        .child(stat_tile(
            t!("settings.remote_cache_total_usage").to_string(),
            total_val,
            total_sub,
            mono.clone(),
            tokens,
        ))
        .child(stat_tile(
            t!("settings.remote_cache_metadata").to_string(),
            meta_val,
            meta_sub,
            mono.clone(),
            tokens,
        ))
        .child(stat_tile(
            t!("settings.remote_cache_images").to_string(),
            img_val,
            img_sub,
            mono,
            tokens,
        ))
}

/// 渲染远程缓存刷新统计与一键清空操作按钮栏。
fn render_remote_cache_actions(
    page: Entity<SettingsPage>,
    available: bool,
    loading: bool,
    clearing: bool,
) -> impl IntoElement {
    let page_refresh = page.clone();
    div()
        .w_full()
        .flex()
        .flex_row()
        .items_center()
        .justify_end()
        .gap(px(8.0))
        .child(
            Button::new("set-remote-cache-refresh")
                .disabled(!available || loading || clearing)
                .icon(IconName::RefreshCw)
                .label(if loading {
                    t!("settings.storage_scanning").to_string()
                } else {
                    t!("settings.storage_refresh").to_string()
                })
                .on_click(move |_, _, cx| refresh_remote_cache_stats(page_refresh.clone(), cx)),
        )
        .child(
            Button::new("set-remote-cache-clear")
                .primary()
                .disabled(!available || clearing)
                .icon(IconName::Trash)
                .label(if clearing {
                    t!("settings.remote_cache_clearing").to_string()
                } else {
                    t!("settings.remote_cache_clear").to_string()
                })
                .on_click(move |_, _, cx| clear_remote_cache(page.clone(), cx)),
        )
}

/// 仅派发后台异步查询远程缓存统计任务（不立即借用 `page`，适用于 `SettingsPage::new` 初始化阶段）。
///
/// 返回 `true` 表示后台任务已成功派发，调用方可将 `remote_cache_loading` 设为 `true`。
pub(crate) fn spawn_remote_cache_stats_task(page: Entity<SettingsPage>, cx: &mut App) -> bool {
    let Some(cache) = cx.global::<AppState>().remote_cache() else {
        return false;
    };

    let Some(task) = TokioRuntime::spawn(cx, async move {
        tokio::task::spawn_blocking(move || cache.stats()).await
    }) else {
        return false;
    };

    cx.spawn(async move |cx: &mut AsyncApp| {
        let outcome = task.await;
        cx.update(|cx| {
            page.update(cx, |s, cx| {
                s.remote_cache_loading = false;
                match outcome {
                    Ok(Ok(Ok(stats))) => s.remote_cache_stats = Some(stats),
                    Ok(Ok(Err(err))) => {
                        tracing::warn!(%err, "failed to load remote cache stats");
                    }
                    Ok(Err(err)) | Err(err) => {
                        tracing::warn!(%err, "remote cache stats task failed");
                    }
                }
                cx.notify();
            });
        });
    })
    .detach();

    true
}

/// 异步刷新远程资源缓存占用统计。
pub(crate) fn refresh_remote_cache_stats(page: Entity<SettingsPage>, cx: &mut App) {
    let spawned = spawn_remote_cache_stats_task(page.clone(), cx);
    page.update(cx, |s, cx| {
        s.remote_cache_loading = spawned;
        if !spawned {
            s.remote_cache_stats = None;
        }
        cx.notify();
    });
}

/// 异步清空全部远程元数据与图标缓存，完成后刷新统计并弹出 Toast 反馈。
pub(crate) fn clear_remote_cache(page: Entity<SettingsPage>, cx: &mut App) {
    if page.read(cx).remote_cache_clearing {
        return;
    }
    let Some(cache) = cx.global::<AppState>().remote_cache() else {
        return;
    };

    page.update(cx, |s, cx| {
        s.remote_cache_clearing = true;
        cx.notify();
    });

    let Some(task) = TokioRuntime::spawn(cx, async move {
        tokio::task::spawn_blocking(move || cache.clear_all()).await
    }) else {
        page.update(cx, |s, cx| {
            s.remote_cache_clearing = false;
            cx.notify();
        });
        return;
    };

    cx.spawn(async move |cx: &mut AsyncApp| {
        let outcome = task.await;
        cx.update(|cx| {
            page.update(cx, |s, cx| {
                s.remote_cache_clearing = false;
                cx.notify();
            });
            match outcome {
                Ok(Ok(Ok(()))) => {
                    let community = cx.global::<AppState>().community.clone();
                    community.update(cx, |s, cx| {
                        s.clear_icon_cache();
                        cx.notify();
                    });
                    refresh_remote_cache_stats(page.clone(), cx);
                    AppState::push_toast(
                        cx,
                        ToastKind::Success,
                        t!("settings.remote_cache_cleared_toast").to_string(),
                    );
                }
                Ok(Ok(Err(err))) => {
                    AppState::push_toast(
                        cx,
                        ToastKind::Error,
                        t!(
                            "settings.remote_cache_clear_failed_toast",
                            error = err.to_string()
                        )
                        .to_string(),
                    );
                }
                Ok(Err(err)) | Err(err) => {
                    AppState::push_toast(
                        cx,
                        ToastKind::Error,
                        t!(
                            "settings.remote_cache_clear_failed_toast",
                            error = err.to_string()
                        )
                        .to_string(),
                    );
                }
            }
        });
    })
    .detach();
}

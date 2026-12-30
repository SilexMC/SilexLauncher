//! 设置页远程资源缓存（`remote_cache.db` + `images/`）统计展示与一键清空卡片。

use std::path::PathBuf;

use gpui_kit::component::ActiveTheme as _;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{Context, IntoElement, ParentElement};
use rust_i18n::t;
use silex_content::cache::DEFAULT_MAX_CACHE_BYTES;

use crate::app::AppState;
use crate::features::settings::SettingsPage;
use crate::features::settings::general::{readonly_path_box, section_card_shell};
use crate::features::settings::storage::{
    StorageActionButton, clear_remote_cache, refresh_remote_cache_stats, storage_actions_bar,
    storage_card_header, storage_stats_row,
};
use crate::ui::format::format_file_size;
use crate::ui::theme::SilexTheme;

/// 渲染远程元数据与图标缓存（`remote_cache.db` + `images/`）统计与一键清空卡片。
///
/// 「缓存总占用」以 `stats.total_disk_bytes` 诚实展示系统目录实际体积；
/// 「元数据索引」展示压缩后体积（`stats.metadata_bytes`）、记录数（`stats.metadata_count`）
/// 以及压缩前原始体积对比（当发生压缩节省时）。
pub(in crate::features::settings) fn render_remote_cache_card(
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

    let loading = page.general.remote_cache_loading;
    let clearing = page.general.remote_cache_clearing;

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
        match &page.general.remote_cache_stats {
            Some(st) => {
                let meta_subtitle = if st.metadata_raw_bytes > st.metadata_bytes {
                    t!(
                        "settings.remote_cache_metadata_count_raw",
                        count = st.metadata_count,
                        raw = format_file_size(st.metadata_raw_bytes)
                    )
                    .to_string()
                } else {
                    t!(
                        "settings.remote_cache_metadata_count",
                        count = st.metadata_count
                    )
                    .to_string()
                };
                (
                    format_file_size(st.total_disk_bytes),
                    t!(
                        "settings.remote_cache_budget",
                        limit = format_file_size(max_bytes)
                    )
                    .to_string(),
                    format_file_size(st.metadata_bytes),
                    meta_subtitle,
                    format_file_size(st.image_bytes),
                    t!("settings.remote_cache_images_count", count = st.image_count).to_string(),
                )
            }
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

    let cache_dir_display = cache_dir.as_ref().map(|dir| dir.display().to_string());

    section_card_shell(tokens)
        .child(storage_card_header(
            t!("settings.remote_cache_title").to_string(),
            t!("settings.remote_cache_desc").to_string(),
            "set-open-remote-cache-dir",
            cache_dir,
            tokens,
        ))
        .when_some(cache_dir_display, |card, display| {
            card.child(readonly_path_box(display, mono.clone(), tokens))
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
            StorageActionButton::new(
                "set-remote-cache-refresh",
                !available || loading || clearing,
                if loading {
                    t!("settings.storage_scanning").to_string()
                } else {
                    t!("settings.storage_refresh").to_string()
                },
                move |_, _, cx| refresh_remote_cache_stats(page_refresh.clone(), cx),
            ),
            StorageActionButton::new(
                "set-remote-cache-clear",
                !available || clearing,
                if clearing {
                    t!("settings.remote_cache_clearing").to_string()
                } else {
                    t!("settings.remote_cache_clear").to_string()
                },
                move |_, _, cx| clear_remote_cache(page_clear.clone(), cx),
            ),
        ))
}

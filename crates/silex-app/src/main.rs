//! `silex-app`：SilexLauncher 桌面应用入口（基于 GPUI + `gpui-kit`）。

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

/// 默认使用 mimalloc 作为桌面端全局 Rust 堆分配器，降低高频小对象分配碎片并加快空闲页归还操作系统。
#[cfg(not(feature = "dhat-heap"))]
#[global_allocator]
static GLOBAL: mimalloc::MiMalloc = mimalloc::MiMalloc;

/// 启用 `dhat-heap` 特性时切换为 DHAT 采样分配器，用于收集堆内存峰值与调用栈热点。
#[cfg(feature = "dhat-heap")]
#[global_allocator]
static GLOBAL: dhat::Alloc = dhat::Alloc;

mod allocator;
mod assets;
mod components;
mod config;
mod i18n;
mod pages;
mod runtime;
mod state;
mod theme;
mod ui;

use gpui_kit::component::TitleBar;
use gpui_kit::{AppContext, TaskExt, WindowBounds, WindowOptions, px, size};
use silex_core::config::LauncherPaths;
use state::AppState;
use theme::LayoutTokens;

rust_i18n::i18n!("locales", fallback = "zh-CN");

fn main() {
    allocator::configure_on_startup();

    #[cfg(feature = "dhat-heap")]
    let _dhat_profiler = dhat::Profiler::new_heap();

    let _ = tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::from_default_env())
        .try_init();

    // 静默清理上次自更新后遗留的旧版本可执行文件
    silex_core::updater::cleanup_old_binary();

    if let Ok(paths) = LauncherPaths::resolve() {
        tracing::info!(
            config_dir = %paths.config_dir.display(),
            "resolved launcher directories"
        );
    }

    let initial_locale = i18n::detect_initial_locale();
    i18n::apply_locale(initial_locale);

    gpui_kit::application()
        .with_assets(assets::SilexAssets)
        .run(move |cx| {
            gpui_kit::init(cx);
            if let Err(err) = runtime::TokioRuntime::init(cx) {
                tracing::error!(%err, "failed to initialize Tokio runtime bridge");
                cx.quit();
                return;
            }
            AppState::init(cx, initial_locale);

            let window_options = WindowOptions {
                window_bounds: Some(WindowBounds::centered(
                    None,
                    size(px(LayoutTokens::WINDOW_W), px(LayoutTokens::WINDOW_H)),
                    cx,
                )),
                window_min_size: Some(size(
                    px(LayoutTokens::WINDOW_MIN_W),
                    px(LayoutTokens::WINDOW_MIN_H),
                )),
                titlebar: Some(TitleBar::title_bar_options()),
                ..WindowOptions::default()
            };

            gpui_kit::open_window(window_options, cx, move |window, cx| {
                cx.new(|cx| ui::LauncherShell::new(window, cx))
            })
            .detach_and_log_err(cx);
        });
}

#[cfg(test)]
#[path = "../tests/unit/mod.rs"]
mod tests;

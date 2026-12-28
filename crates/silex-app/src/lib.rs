//! `silex-app`：SilexLauncher 桌面应用核心库（基于 GPUI + `gpui-kit`）。

mod app;
mod features;
mod infra;
mod pages;
mod shell_legacy;
mod state;
mod tray;
mod ui;

use infra::{allocator, assets, i18n, runtime};
use silex_core::config::LauncherPaths;
use state::AppState;

rust_i18n::i18n!("locales", fallback = "zh-CN");

/// 启动 SilexLauncher 桌面应用并进入 GPUI 事件循环。
pub fn run() {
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
        .with_quit_mode(gpui_kit::QuitMode::Explicit)
        .with_assets(assets::SilexAssets)
        .run(move |cx| {
            gpui_kit::init(cx);
            if let Err(err) = runtime::TokioRuntime::init(cx) {
                tracing::error!(%err, "failed to initialize Tokio runtime bridge");
                cx.quit();
                return;
            }
            features::accounts::AccountStoreGlobal::init(cx);
            features::community::CommunityStoreGlobal::init(cx);
            features::downloads::DownloadStoreGlobal::init(cx);
            features::instances::InstanceStoreGlobal::init(cx);
            features::instances::ResourcesStoreGlobal::init(cx);
            features::instances::WorldsStoreGlobal::init(cx);
            features::session::LogStoreGlobal::init(cx);
            AppState::init(cx, initial_locale);
            AppState::set_log_window_opener(cx, features::session::open_or_focus_log_window);
            tray::init(cx);
            tray::open_main_window(cx);
        });
}

#[cfg(test)]
#[path = "../tests/unit/mod.rs"]
mod tests;

//! 应用启动引导与跨层依赖倒置装配。
//!
//! 统一负责：
//! 1. 分配器、日志与初始语言初始化；
//! 2. 确定顺序初始化 `app/` 与全部 `features/*` 的 `Global` 状态 Store；
//! 3. 向 `AppState` 注入日志窗口、系统托盘、路由裁剪与配置持久化钩子；
//! 4. 触发启动期后台维护、账号加载、实例与 Java 扫描，并打开主窗口。

use gpui_kit::App;
use silex_content::modrinth::ProjectType;
use silex_core::config::LauncherPaths;

use crate::app::downloads::{DownloadCategory, DownloadStoreGlobal};
use crate::app::navigation::{FeatureHooks, InstanceBrowsePreset, RouteTransitionHooks, TrayHooks};
use crate::app::{AppState, NavRoute, maintenance, services};
use crate::features::accounts::{AccountStoreGlobal, actions as account_actions};
use crate::features::community::core::CommunityStoreState;
use crate::features::community::{
    CommunityStoreGlobal, actions as community_actions, install as community_install,
};
use crate::features::instances::{InstanceStoreGlobal, ResourcesStoreGlobal, WorldsStoreGlobal};
use crate::features::session::LogStoreGlobal;
use crate::features::settings::store::update_and_persist_config;
use crate::infra::{allocator, assets, i18n, runtime};
use crate::shell::tray;
use crate::ui::theme::SilexTheme;

/// 启动 SilexLauncher 桌面应用并进入 GPUI 事件循环。
pub(crate) fn run() {
    allocator::configure_on_startup();

    #[cfg(feature = "dhat-heap")]
    let _dhat_profiler = dhat::Profiler::new_heap();

    drop(
        tracing_subscriber::fmt()
            .with_env_filter(tracing_subscriber::EnvFilter::from_default_env())
            .try_init(),
    );

    #[cfg(target_os = "windows")]
    let Some(_single_instance) =
        crate::shell::tray_windows::SingleInstanceGuard::try_acquire_or_activate()
    else {
        tracing::info!("another SilexLauncher instance is already running; exiting");
        return;
    };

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
            init_stores_and_shell(cx, initial_locale);
        });
}

fn init_stores_and_shell(cx: &mut App, initial_locale: i18n::AppLocale) {
    // 1. 按确定顺序初始化全部业务域 `Global` Store
    LogStoreGlobal::init(cx);
    AccountStoreGlobal::init(cx);
    DownloadStoreGlobal::init(cx);
    InstanceStoreGlobal::init(cx);
    ResourcesStoreGlobal::init(cx);
    WorldsStoreGlobal::init(cx);
    CommunityStoreGlobal::init(cx);

    // 2. 读取目录与配置并初始化主题与 `AppState`
    let services::BootstrapConfig {
        paths,
        config,
        locale: effective_locale,
    } = services::bootstrap_paths_and_config(initial_locale);
    i18n::apply_locale(effective_locale);
    SilexTheme::init_from_config(cx, &config.theme);

    let page_size = config.community_page_size;
    let initial_layout = config.storage_layout();
    let remote_cache = AppState::init_with_config(cx, effective_locale, config, paths);

    let community = CommunityStoreGlobal::entity(cx);
    community.update(cx, |s, _| {
        s.search.limit = page_size.clamp(1, 100);
    });

    // 3. 注入上层钩子，保证 `app/` 与 `features/` 对 `shell/` 及跨层依赖零直接引用
    AppState::set_log_window_opener(cx, crate::features::session::open_or_focus_log_window);
    AppState::set_tray_hooks(
        cx,
        TrayHooks {
            hide_to_tray: tray::hide_to_tray,
            is_in_tray: tray::is_in_tray,
            restore_from_tray: tray::restore_from_tray,
        },
    );
    AppState::set_route_hooks(
        cx,
        RouteTransitionHooks {
            on_leave: on_route_leave,
            on_enter: on_route_enter,
        },
    );
    AppState::set_config_persister(cx, |cx, mutate| {
        update_and_persist_config(cx, mutate, None);
    });
    AppState::set_feature_hooks(
        cx,
        FeatureHooks {
            launch_world: crate::features::session::start_launch_world,
            import_mrpack: community_install::import_mrpack_file,
            import_external_dir:
                crate::features::downloads::loader::actions::start_external_dir_import,
            open_community_project,
            browse_instance_community,
        },
    );

    // 4. 启动期后台任务与初始数据加载
    if let Some(cache) = remote_cache {
        maintenance::spawn_startup_cache_maintenance(cx, cache);
    }
    account_actions::load_accounts(cx);
    let instances = InstanceStoreGlobal::entity(cx);
    instances.update(cx, |state, cx| {
        state.refresh_instances(initial_layout, cx);
        state.refresh_javas(cx);
    });

    // 5. 初始化系统托盘并打开主窗口
    tray::init(cx);
    tray::open_main_window(cx);
}

fn on_route_leave(cx: &mut App, prev_route: NavRoute) {
    match prev_route {
        NavRoute::Downloads => {
            let community = CommunityStoreGlobal::entity(cx);
            let downloads = DownloadStoreGlobal::entity(cx);
            community.update(cx, CommunityStoreState::trim_on_route_leave);
            downloads.update(cx, |s, _| s.trim_on_route_leave());
            AppState::schedule_deferred_memory_collect(cx);
        }
        NavRoute::Instances => {
            let resources = ResourcesStoreGlobal::entity(cx);
            resources.update(cx, |s, cx| s.clear_icon_cache(cx));
            AppState::schedule_deferred_memory_collect(cx);
        }
        NavRoute::Wardrobe => {
            AppState::schedule_deferred_memory_collect(cx);
        }
        NavRoute::Home | NavRoute::Settings => {}
    }
}

fn on_route_enter(cx: &mut App, next_route: NavRoute) {
    match next_route {
        NavRoute::Downloads => {
            let downloads = DownloadStoreGlobal::entity(cx);
            let category = downloads.read(cx).category;
            if crate::features::community::category_to_project_type(category).is_some() {
                crate::features::community::icons::prefetch_current_community_icons(cx);
            }
        }
        NavRoute::Instances => {
            crate::features::instances::resources::actions::reload_active_icons(cx);
        }
        NavRoute::Home | NavRoute::Wardrobe | NavRoute::Settings => {}
    }
}

fn open_community_project(
    cx: &mut App,
    category: DownloadCategory,
    project_type: ProjectType,
    project_id: String,
) {
    let downloads = DownloadStoreGlobal::entity(cx);
    let community = CommunityStoreGlobal::entity(cx);
    downloads.update(cx, |s, cx| s.set_category(category, cx));
    community.update(cx, |s, cx| s.set_project_type(project_type, cx));
    AppState::set_route(cx, NavRoute::Downloads);
    community_actions::open_project_detail(cx, project_id);
}

fn browse_instance_community(
    cx: &mut App,
    category: DownloadCategory,
    project_type: ProjectType,
    preset: Option<InstanceBrowsePreset>,
) {
    let downloads = DownloadStoreGlobal::entity(cx);
    downloads.update(cx, |s, cx| s.set_category(category, cx));
    if let Some(info) = preset {
        let community = CommunityStoreGlobal::entity(cx);
        community.update(cx, |s, cx| {
            s.preset_for_instance(
                project_type,
                info.instance_id,
                info.mc_version,
                info.loader_slug,
                cx,
            );
        });
        // 先完成路由切换再发起新搜索，避免 transition_route 中的图标恢复逻辑干扰本次搜索批次
        AppState::set_route(cx, NavRoute::Downloads);
        community_actions::search_projects(cx, true);
    } else {
        AppState::set_route(cx, NavRoute::Downloads);
        community_actions::switch_project_type_and_search(cx, project_type);
    }
}

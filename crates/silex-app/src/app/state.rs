//! 全局应用状态中枢（路由、语言、主题、配置与跨层依赖倒置钩子）。

mod actions;

use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui_kit::{AnyWindowHandle, App, Global};
use silex_content::cache::{ImageCache, RemoteCache};
use silex_core::auth::AccountService;
use silex_core::config::{AppConfig, LauncherPaths};
use silex_core::net::MirrorProvider;
use silex_core::sys::memory::SystemMemoryInfo;
use tokio::sync::Mutex;

use crate::app::navigation::{
    ConfigPersistHook, FeatureHooks, LogWindowOpener, NavRoute, RouteTransitionHooks,
    SettingsSection, TrayHooks,
};
use crate::app::services;
use crate::app::toast::ToastItem;
use crate::infra::i18n::AppLocale;
use crate::infra::runtime::TokioRuntime;

/// 注册在 GPUI `Global` 中的应用根状态协调器。
pub(crate) struct AppState {
    /// 当前顶栏激活路由。
    pub(crate) route: NavRoute,
    /// 待消费的设置页目标分区（跨页直达设置子分区时使用）。
    pub(crate) pending_settings_section: Option<SettingsSection>,
    /// 待消费的缺失 Java 主版本引导提示（启动缺 Java 时自动展开下载面板并高亮对应版本）。
    pub(crate) pending_java_download_major: Option<u32>,
    /// 缓存的本机物理内存探测快照（节流 2 秒，避免动画帧反复系统调用）。
    pub(super) sys_memory_cache: Option<(Instant, Option<SystemMemoryInfo>)>,
    /// 当前界面语言。
    pub(crate) locale: AppLocale,
    /// 当前已加载的应用持久化配置。
    pub(crate) config: AppConfig,
    /// 启动器标准跨平台目录布局。
    pub(crate) paths: Option<LauncherPaths>,
    /// 独立日志窗口单例句柄守卫（防止重复弹出多个日志窗）。
    pub(crate) log_window: Option<AnyWindowHandle>,
    /// 独立日志窗口打开或聚焦回调（由应用壳层注册）。
    pub(super) log_window_opener: Option<LogWindowOpener>,
    /// 路由切换生命周期回调（由应用壳层注册）。
    pub(super) route_hooks: Option<RouteTransitionHooks>,
    /// 系统托盘操作回调（由应用壳层注册）。
    pub(super) tray_hooks: Option<TrayHooks>,
    /// 跨业务切片导航与协同动作钩子（由应用壳层注册）。
    pub(super) feature_hooks: Option<FeatureHooks>,
    /// 全局配置异步持久化回调（由应用壳层注册）。
    pub(super) config_persister: Option<ConfigPersistHook>,
    /// 主页右下角灵动状态岛当前轮替索引。
    pub(crate) home_activity_index: usize,
    /// 活跃 Toast 队列。
    pub(crate) toasts: Vec<ToastItem>,
    pub(super) next_toast_id: u64,
    /// 离页延迟堆回收防抖序号。
    route_gc_seq: u64,

    /// 共享账号服务句柄（支持持久化 OS Keyring 与显式内存临时会话）。
    pub(crate) account_service: Option<Arc<Mutex<AccountService>>>,
    /// 全局共享 HTTP 客户端（复用连接池、User-Agent、超时与代理策略）。
    pub(crate) http_client: reqwest::Client,
    /// 全局共享镜像源路由器（跨请求保留熔断冷却与 EMA 延迟感知健康状态）。
    pub(crate) mirror_provider: Arc<dyn MirrorProvider>,
    /// 全局远端元数据与图片索引缓存（`remote_cache.db`）。
    pub(crate) remote_cache: Option<Arc<RemoteCache>>,
    /// 全局远端图标缓存与 128x128 WebP 转码管理器。
    pub(crate) image_cache: Option<Arc<ImageCache>>,
}

impl Global for AppState {}

impl AppState {
    /// 使用已加载的配置与路径初始化 `AppState`，并返回远端缓存句柄供壳层派发维护任务。
    pub(crate) fn init_with_config(
        cx: &mut App,
        effective_locale: AppLocale,
        config: AppConfig,
        paths: Option<LauncherPaths>,
    ) -> Option<Arc<RemoteCache>> {
        let account_service = services::build_account_service(paths.as_ref());
        let remote_cache = services::open_remote_cache(paths.as_ref());
        let network = services::build_network_services(&config, remote_cache.as_ref());
        let remote_cache_for_cleanup = remote_cache.as_ref().map(Arc::clone);

        cx.set_global(Self {
            route: NavRoute::Home,
            pending_settings_section: None,
            pending_java_download_major: None,
            sys_memory_cache: None,
            locale: effective_locale,
            config,
            paths,
            log_window: None,
            log_window_opener: None,
            route_hooks: None,
            tray_hooks: None,
            feature_hooks: None,
            config_persister: None,
            home_activity_index: 0,
            toasts: Vec::new(),
            next_toast_id: 1,
            route_gc_seq: 0,
            account_service,
            http_client: network.http_client,
            mirror_provider: network.mirror_provider,
            remote_cache,
            image_cache: network.image_cache,
        });

        remote_cache_for_cleanup
    }

    /// 获取全局共享 HTTP 客户端克隆（底层 `Arc` 复用连接池）。
    pub(crate) fn http_client(&self) -> reqwest::Client {
        self.http_client.clone()
    }

    /// 获取全局远端元数据与图片索引缓存句柄（若打开失败返回 `None`）。
    pub(crate) fn remote_cache(&self) -> Option<Arc<RemoteCache>> {
        self.remote_cache.as_ref().map(Arc::clone)
    }

    /// 获取全局远端图标缓存与 128x128 WebP 转码管理器句柄。
    pub(crate) fn image_cache(&self) -> Option<Arc<ImageCache>> {
        self.image_cache.as_ref().map(Arc::clone)
    }

    /// 获取全局共享镜像源路由器句柄（跨请求共享健康状态、熔断冷却与延迟记忆）。
    pub(crate) fn mirror_provider(&self) -> Arc<dyn MirrorProvider> {
        Arc::clone(&self.mirror_provider)
    }

    /// 根据最新的代理与镜像策略重建共享 HTTP 客户端、镜像路由器及图片缓存解析器。
    pub(crate) fn rebuild_network_services(&mut self) {
        let network = services::build_network_services(&self.config, self.remote_cache.as_ref());
        self.http_client = network.http_client;
        self.mirror_provider = network.mirror_provider;
        self.image_cache = network.image_cache;
    }

    /// 防抖调度一次延迟空闲堆页归还（躲开 220ms 路由切换动画与对象异步析构窗口）。
    pub(crate) fn schedule_deferred_memory_collect(cx: &mut App) {
        let seq = {
            let state = cx.global_mut::<Self>();
            state.route_gc_seq = state.route_gc_seq.wrapping_add(1);
            state.route_gc_seq
        };
        cx.spawn(async move |cx| {
            cx.background_executor()
                .timer(Duration::from_millis(400))
                .await;
            cx.update(|cx| {
                if cx.global::<Self>().route_gc_seq == seq {
                    crate::infra::allocator::collect(true);
                    TokioRuntime::spawn_detached(cx, async {
                        crate::infra::allocator::collect(true);
                    });
                }
            });
        })
        .detach();
    }

    /// 统一处理主路由切换：通过壳层注入的生命周期钩子完成离页裁剪与切回预热。
    pub(super) fn transition_route(
        cx: &mut App,
        next_route: NavRoute,
        pending_settings: Option<SettingsSection>,
    ) {
        let (prev_route, route_hooks) = {
            let state = cx.global_mut::<Self>();
            let prev = state.route;
            if let Some(section) = pending_settings {
                state.pending_settings_section = Some(section);
            }
            state.route = next_route;
            (prev, state.route_hooks)
        };

        if prev_route != next_route {
            if let Some(hooks) = route_hooks {
                (hooks.on_leave)(cx, prev_route);
                (hooks.on_enter)(cx, next_route);
            }
            cx.refresh_windows();
        } else if pending_settings.is_some() {
            cx.refresh_windows();
        }
    }
}

#[cfg(test)]
#[path = "../../tests/unit/app/state.rs"]
mod tests;

//! 全局应用状态中枢（路由、语言、主题、配置与子域 Entity 协调）。

mod actions;

use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui_kit::{AnyWindowHandle, App, AppContext, Entity, Global};
use silex_content::cache::{DEFAULT_MAX_CACHE_BYTES, ImageCache, RemoteCache};
use silex_core::auth::{AccountService, AccountStore};
use silex_core::config::{AppConfig, ConfigStore, LauncherPaths};
use silex_core::net::{DefaultMirrorProvider, MirrorProvider};
use silex_core::platform::memory::SystemMemoryInfo;
use tokio::sync::Mutex;

use crate::i18n::{self, AppLocale};
use crate::pages::settings::SettingsSection;
use crate::runtime::TokioRuntime;
use crate::state::accounts::{AccountStoreState, actions as account_actions};
use crate::state::downloads::DownloadStoreState;
use crate::state::downloads::community::CommunityStoreState;
use crate::state::instances::InstanceStoreState;
use crate::state::instances::resources::ResourcesStoreState;
use crate::state::instances::worlds::WorldsStoreState;
use crate::state::network::{build_image_cache, build_shared_http_client};
use crate::state::session::logs::LogStore;
use crate::theme::SilexTheme;

/// 顶栏 4 项纯净二字主路由。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[allow(dead_code)]
pub(crate) enum NavRoute {
    /// 主页（双岛启动台）。
    #[default]
    Home,
    /// 实例库与详情页。
    Instances,
    /// 原版与社区下载中心。
    Downloads,
    /// 7 项全局设置页。
    Settings,
    /// 3D 皮肤衣柜全幅页（入口位于账号浮层菜单）。
    Wardrobe,
}

/// 轻量级 Toast 提示严重级别。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[allow(dead_code)]
pub(crate) enum ToastKind {
    /// 常规信息。
    Info,
    /// 成功反馈。
    Success,
    /// 警告提示。
    Warning,
    /// 错误提示。
    Error,
}

/// 单条界面 Toast 通知。
#[derive(Debug, Clone, PartialEq, Eq)]
#[allow(dead_code)]
pub(crate) struct ToastItem {
    /// 递增唯一标识。
    pub(crate) id: u64,
    /// 提示级别。
    pub(crate) kind: ToastKind,
    /// 本地化展示文案。
    pub(crate) message: String,
}

/// 注册在 GPUI `Global` 中的应用根状态协调器。
#[allow(dead_code)]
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
    /// 主页右下角灵动状态岛当前轮替索引。
    pub(crate) home_activity_index: usize,
    /// 活跃 Toast 队列。
    pub(crate) toasts: Vec<ToastItem>,
    pub(super) next_toast_id: u64,
    /// 离页延迟堆回收防抖序号。
    route_gc_seq: u64,

    /// 账号状态实体。
    pub(crate) accounts: Entity<AccountStoreState>,
    /// 实例与启动状态实体。
    pub(crate) instances: Entity<InstanceStoreState>,
    /// 下载中心状态实体。
    pub(crate) downloads: Entity<DownloadStoreState>,
    /// 实例内容与全局资源库状态实体。
    pub(crate) resources: Entity<ResourcesStoreState>,
    /// Modrinth 社区资源检索与安装状态实体。
    pub(crate) community: Entity<CommunityStoreState>,
    /// 单人世界存档 NBT 状态实体。
    pub(crate) worlds: Entity<WorldsStoreState>,
    /// 跨窗口共享的实时脱敏日志实体。
    pub(crate) logs: Entity<LogStore>,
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

#[allow(dead_code)]
impl AppState {
    /// 初始化全局状态、加载 `config.toml` 并创建各业务域实体。
    pub(crate) fn init(cx: &mut App, initial_locale: AppLocale) {
        let paths = LauncherPaths::resolve().ok();
        if let Some(p) = paths.as_ref()
            && let Err(err) = p.ensure_base_dirs()
        {
            tracing::warn!(%err, "failed to pre-create launcher portable directories");
        }
        let config = paths
            .as_ref()
            .and_then(|p| {
                ConfigStore::new(p.config_file(), p.default_minecraft_dir())
                    .load()
                    .ok()
            })
            .map(|outcome| outcome.config)
            .unwrap_or_else(|| {
                let fallback_mc = paths
                    .as_ref()
                    .map(|p| p.default_minecraft_dir())
                    .unwrap_or_else(|| std::path::PathBuf::from(".minecraft"));
                AppConfig::with_default_minecraft_dir(fallback_mc)
            });

        let effective_locale = config
            .locale
            .as_deref()
            .and_then(AppLocale::from_code)
            .unwrap_or(initial_locale);
        i18n::apply_locale(effective_locale);
        SilexTheme::init_from_config(cx, &config.theme);

        let accounts = cx.new(|_| AccountStoreState::new());
        let versions = cx.new(|_| InstanceStoreState::new());
        let downloads = cx.new(|_| DownloadStoreState::new());
        let resources = cx.new(|_| ResourcesStoreState::new());
        let modrinth = cx.new(|_| CommunityStoreState::with_limit(config.community_page_size));
        let worlds = cx.new(|_| WorldsStoreState::new());
        let logs = cx.new(|_| LogStore::new());

        let initial_layout = config.storage_layout();

        let account_service = paths.as_ref().map(|p| {
            Arc::new(Mutex::new(AccountService::with_os_keyring(
                AccountStore::from_paths(p),
            )))
        });

        let http_client = build_shared_http_client(&config);
        let mirror_provider: Arc<dyn MirrorProvider> =
            Arc::new(DefaultMirrorProvider::from_app_config(&config));
        let remote_cache = paths.as_ref().and_then(|p| {
            match RemoteCache::open(
                p.remote_cache_db(),
                p.image_cache_dir(),
                DEFAULT_MAX_CACHE_BYTES,
            ) {
                Ok(cache) => Some(Arc::new(cache)),
                Err(err) => {
                    tracing::warn!(
                        %err,
                        "failed to open remote_cache.db, running without persistent remote cache"
                    );
                    None
                }
            }
        });
        let image_cache = build_image_cache(remote_cache.as_ref(), &http_client, &mirror_provider);
        let remote_cache_for_cleanup = remote_cache.clone();

        cx.set_global(Self {
            route: NavRoute::Home,
            pending_settings_section: None,
            pending_java_download_major: None,
            sys_memory_cache: None,
            locale: effective_locale,
            config,
            paths,
            log_window: None,
            home_activity_index: 0,
            toasts: Vec::new(),
            next_toast_id: 1,
            route_gc_seq: 0,
            accounts,
            instances: versions.clone(),
            downloads,
            resources,
            community: modrinth,
            worlds,
            logs,
            account_service,
            http_client,
            mirror_provider,
            remote_cache,
            image_cache,
        });

        if let Some(cache) = remote_cache_for_cleanup {
            let _ = TokioRuntime::spawn(cx, async move {
                let _ = tokio::task::spawn_blocking(move || {
                    match cache.cleanup_orphan_image_files() {
                        Ok(removed) if removed > 0 => {
                            tracing::info!(
                                removed,
                                "cleaned up orphan cached image files on startup"
                            );
                        }
                        Ok(_) => {}
                        Err(err) => {
                            tracing::warn!(%err, "failed to cleanup orphan cached image files");
                        }
                    }
                    match cache.prune_expired_metadata() {
                        Ok(pruned) if pruned > 0 => {
                            tracing::info!(
                                pruned,
                                "pruned expired remote metadata cache entries on startup"
                            );
                        }
                        Ok(_) => {}
                        Err(err) => {
                            tracing::warn!(%err, "failed to prune expired remote metadata cache");
                        }
                    }
                    match cache.evict_to_budget() {
                        Ok(report) if report.evicted_metadata > 0 || report.evicted_images > 0 => {
                            tracing::info!(
                                evicted_metadata = report.evicted_metadata,
                                evicted_images = report.evicted_images,
                                "evicted oversized remote cache entries to budget on startup"
                            );
                        }
                        Ok(_) => {}
                        Err(err) => {
                            tracing::warn!(%err, "failed to evict remote cache to budget");
                        }
                    }
                })
                .await;
            });
        }

        account_actions::load_accounts(cx);
        versions.update(cx, |state, cx| {
            state.refresh_instances(initial_layout, cx);
            state.refresh_javas(cx);
        });
    }

    /// 获取全局共享 HTTP 客户端克隆（底层 `Arc` 复用连接池）。
    pub(crate) fn http_client(&self) -> reqwest::Client {
        self.http_client.clone()
    }

    /// 获取全局远端元数据与图片索引缓存句柄（若打开失败返回 `None`）。
    pub(crate) fn remote_cache(&self) -> Option<Arc<RemoteCache>> {
        self.remote_cache.clone()
    }

    /// 获取全局远端图标缓存与 128x128 WebP 转码管理器句柄。
    pub(crate) fn image_cache(&self) -> Option<Arc<ImageCache>> {
        self.image_cache.clone()
    }

    /// 获取全局共享镜像源路由器句柄（跨请求共享健康状态、熔断冷却与延迟记忆）。
    pub(crate) fn mirror_provider(&self) -> Arc<dyn MirrorProvider> {
        Arc::clone(&self.mirror_provider)
    }

    /// 根据最新的代理与镜像策略重建共享 HTTP 客户端、镜像路由器及图片缓存解析器。
    pub(crate) fn rebuild_network_services(&mut self) {
        self.http_client = build_shared_http_client(&self.config);
        self.mirror_provider = Arc::new(DefaultMirrorProvider::from_app_config(&self.config));
        self.image_cache = build_image_cache(
            self.remote_cache.as_ref(),
            &self.http_client,
            &self.mirror_provider,
        );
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
                    crate::allocator::collect(true);
                    let _ = TokioRuntime::spawn(cx, async {
                        crate::allocator::collect(true);
                    });
                }
            });
        })
        .detach();
    }

    /// 统一处理主路由切换：离页时主动裁剪重页面状态并防抖归还空闲堆页，切回下载页时无缝恢复列表图标。
    pub(super) fn transition_route(
        cx: &mut App,
        next_route: NavRoute,
        pending_settings: Option<SettingsSection>,
    ) {
        let (prev_route, community, resources, downloads) = {
            let state = cx.global_mut::<Self>();
            let prev = state.route;
            if let Some(section) = pending_settings {
                state.pending_settings_section = Some(section);
            }
            state.route = next_route;
            (
                prev,
                state.community.clone(),
                state.resources.clone(),
                state.downloads.clone(),
            )
        };

        if prev_route != next_route {
            match prev_route {
                NavRoute::Downloads => {
                    community.update(cx, |s, cx| s.trim_on_route_leave(cx));
                    downloads.update(cx, |s, _| s.trim_on_route_leave());
                    Self::schedule_deferred_memory_collect(cx);
                }
                NavRoute::Instances => {
                    resources.update(cx, |s, cx| s.clear_icon_cache(cx));
                    Self::schedule_deferred_memory_collect(cx);
                }
                NavRoute::Wardrobe => {
                    Self::schedule_deferred_memory_collect(cx);
                }
                NavRoute::Home | NavRoute::Settings => {}
            }

            if next_route == NavRoute::Downloads {
                let category = downloads.read(cx).category;
                if crate::state::downloads::community::category_to_project_type(category).is_some()
                {
                    crate::state::downloads::community::icons::prefetch_current_community_icons(cx);
                }
            }

            cx.refresh_windows();
        } else if pending_settings.is_some() {
            cx.refresh_windows();
        }
    }
}

//! 全局应用状态中枢（路由、语言、主题、配置与子域 Entity 协调）。

use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui_kit::{AnyWindowHandle, App, AppContext, Entity, Global, WindowAppearance};
use silex_content::cache::{DEFAULT_MAX_CACHE_BYTES, ImageCache, RemoteCache};
use silex_core::auth::{AccountService, AccountStore};
use silex_core::config::{AppConfig, ConfigStore, GlobalLaunchConfig, LauncherPaths, ThemeConfig};
use silex_core::instance::DEFAULT_MAX_MEMORY_MB;
use silex_core::net::{DefaultMirrorProvider, MirrorProvider};
use silex_core::platform::memory::{SystemMemoryInfo, probe_system_memory};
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
use crate::theme::{AccentId, SilexTheme, SilexThemeMode, WindowBackdropMode};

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
    sys_memory_cache: Option<(Instant, Option<SystemMemoryInfo>)>,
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
    next_toast_id: u64,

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
                let _ =
                    tokio::task::spawn_blocking(move || match cache.cleanup_orphan_image_files() {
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

    /// 统一处理主路由切换：离页时主动释放对应页面的 GPUI 图片资产，切回下载页时无缝恢复当前列表图标。
    fn transition_route(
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
                    community.update(cx, |s, cx| {
                        s.cancel_prefetches();
                        s.clear_icon_cache(cx);
                    });
                }
                NavRoute::Instances => {
                    resources.update(cx, |s, cx| s.clear_icon_cache(cx));
                }
                NavRoute::Home | NavRoute::Settings | NavRoute::Wardrobe => {}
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

    /// 切换顶栏主路由并刷新窗口。
    pub(crate) fn set_route(cx: &mut App, route: NavRoute) {
        Self::transition_route(cx, route, None);
    }

    /// 切换至设置页并直达指定子分区。
    pub(crate) fn open_settings_section(cx: &mut App, section: SettingsSection) {
        Self::transition_route(cx, NavRoute::Settings, Some(section));
    }

    /// 切换至设置 → Java 分区，自动展开下载面板并高亮指定缺失的 Java 主版本。
    pub(crate) fn open_java_download_guide(cx: &mut App, required_major: u32) {
        cx.global_mut::<Self>().pending_java_download_major = Some(required_major);
        Self::transition_route(cx, NavRoute::Settings, Some(SettingsSection::Java));
    }

    /// 获取带 2 秒节流缓存的本机物理内存探测快照。
    pub(crate) fn cached_system_memory(cx: &mut App) -> Option<SystemMemoryInfo> {
        const REFRESH_INTERVAL: Duration = Duration::from_secs(2);
        let now = Instant::now();
        let state = cx.global_mut::<Self>();
        if let Some((updated_at, info)) = state.sys_memory_cache
            && now.duration_since(updated_at) < REFRESH_INTERVAL
        {
            return info;
        }
        let info = probe_system_memory();
        state.sys_memory_cache = Some((now, info));
        info
    }

    /// 根据实例覆写、全局启动配置与本机内存探测，解析当前生效的游戏最大内存（MiB）。
    pub(crate) fn resolve_effective_max_memory_mb(
        instance_override_mb: Option<u32>,
        launch_cfg: &GlobalLaunchConfig,
        sys_memory: Option<SystemMemoryInfo>,
    ) -> u32 {
        if let Some(mb) = instance_override_mb {
            return mb.max(512);
        }
        if launch_cfg.memory_auto {
            return sys_memory
                .map(|m| m.recommend(None).max_mb)
                .unwrap_or(DEFAULT_MAX_MEMORY_MB);
        }
        launch_cfg.memory_max_mb.max(512)
    }

    /// 热切换界面语言、持久化至 `config.toml` 并显式刷新全部窗口（同步更新独立日志窗）。
    pub(crate) fn set_locale(cx: &mut App, locale: AppLocale) {
        cx.global_mut::<Self>().locale = locale;
        i18n::apply_locale(locale);
        crate::state::settings::update_and_persist_config(
            cx,
            move |cfg| cfg.locale = Some(locale.code().to_owned()),
            None,
        );
    }

    /// 热切换明暗主题与强调色、持久化至 `config.toml` 并刷新全部窗口。
    pub(crate) fn set_theme(cx: &mut App, mode: SilexThemeMode, accent: AccentId) {
        SilexTheme::apply(cx, mode, accent);
        crate::state::settings::update_and_persist_config(
            cx,
            move |cfg| {
                cfg.theme.mode = mode.to_config();
                cfg.theme.accent = accent.id().to_owned();
            },
            None,
        );
    }

    /// 切换「跟随系统主题」开关并持久化至 `config.toml`；开启时立即同步当前系统外观，关闭时恢复手动模式。
    pub(crate) fn set_follow_system_theme(
        cx: &mut App,
        follow: bool,
        system_appearance: WindowAppearance,
    ) {
        let cur = SilexTheme::current(cx);
        let target_mode = if follow {
            SilexThemeMode::from_window_appearance(system_appearance)
        } else {
            SilexThemeMode::from_config(cx.global::<Self>().config.theme.mode)
        };
        SilexTheme::apply(cx, target_mode, cur.accent);
        crate::state::settings::update_and_persist_config(
            cx,
            move |cfg| cfg.theme.follow_system = follow,
            None,
        );
    }

    /// 若当前启用了「跟随系统主题」，按操作系统窗口外观实时同步明暗模式（不触发写盘）。
    pub(crate) fn sync_system_theme_if_following(
        cx: &mut App,
        system_appearance: WindowAppearance,
    ) {
        if !cx.global::<Self>().config.theme.follow_system {
            return;
        }
        let cur = SilexTheme::current(cx);
        let target_mode = SilexThemeMode::from_window_appearance(system_appearance);
        if cur.mode != target_mode {
            SilexTheme::apply(cx, target_mode, cur.accent);
            cx.refresh_windows();
        }
    }

    /// 实时预览窗口级系统毛玻璃材质与背景不透明度（滑块拖动期间使用，不触发写盘）。
    pub(crate) fn set_backdrop_preview(
        cx: &mut App,
        backdrop: WindowBackdropMode,
        backdrop_opacity: f32,
    ) {
        SilexTheme::apply_backdrop(cx, backdrop, backdrop_opacity);
        cx.refresh_windows();
    }

    /// 热切换窗口级系统毛玻璃材质与背景不透明度、持久化至 `config.toml` 并刷新全部窗口。
    pub(crate) fn set_backdrop(cx: &mut App, backdrop: WindowBackdropMode, backdrop_opacity: f32) {
        SilexTheme::apply_backdrop(cx, backdrop, backdrop_opacity);
        let opacity_percent = ThemeConfig::opacity_f32_to_percent(backdrop_opacity);
        crate::state::settings::update_and_persist_config(
            cx,
            move |cfg| {
                cfg.theme.backdrop = backdrop.to_config();
                cfg.theme.backdrop_opacity_percent = opacity_percent;
            },
            None,
        );
    }

    /// 记录或清理独立日志窗口句柄。
    pub(crate) fn set_log_window(cx: &mut App, handle: Option<AnyWindowHandle>) {
        cx.global_mut::<Self>().log_window = handle;
    }

    /// 推入一条 Toast 通知（到时自动消失，也可点击提前关闭）。
    pub(crate) fn push_toast(cx: &mut App, kind: ToastKind, message: impl Into<String>) -> u64 {
        let state = cx.global_mut::<Self>();
        let id = state.next_toast_id;
        state.next_toast_id = state.next_toast_id.saturating_add(1);
        state.toasts.push(ToastItem {
            id,
            kind,
            message: message.into(),
        });
        cx.refresh_windows();

        let ttl = match kind {
            ToastKind::Error => std::time::Duration::from_secs(5),
            ToastKind::Info | ToastKind::Success | ToastKind::Warning => {
                std::time::Duration::from_millis(3500)
            }
        };
        cx.spawn(async move |cx| {
            cx.background_executor().timer(ttl).await;
            cx.update(|cx| Self::dismiss_toast(cx, id));
        })
        .detach();

        id
    }

    /// 切换主页右下角灵动状态岛的当前卡片索引。
    pub(crate) fn set_home_activity_index(cx: &mut App, index: usize) {
        let state = cx.global_mut::<Self>();
        if state.home_activity_index != index {
            state.home_activity_index = index;
            cx.refresh_windows();
        }
    }

    /// 按滚轮偏移循环切换主页右下角灵动状态岛卡片。
    pub(crate) fn cycle_home_activity(cx: &mut App, delta: isize, total: usize) {
        if total <= 1 {
            return;
        }
        let state = cx.global_mut::<Self>();
        let cur = state.home_activity_index % total;
        let next = (cur as isize + delta).rem_euclid(total as isize) as usize;
        state.home_activity_index = next;
        cx.refresh_windows();
    }

    /// 在系统文件管理器中打开指定目录（若目录尚不存在则先自动创建，避免 Windows Explorer 回退到「文档」）。
    pub(crate) fn open_folder(path: &std::path::Path) {
        if !path.exists() {
            let _ = std::fs::create_dir_all(path);
        }
        #[cfg(target_os = "windows")]
        let _ = std::process::Command::new("explorer").arg(path).spawn();
        #[cfg(target_os = "macos")]
        let _ = std::process::Command::new("open").arg(path).spawn();
        #[cfg(all(unix, not(target_os = "macos")))]
        let _ = std::process::Command::new("xdg-open").arg(path).spawn();
    }

    /// 关闭指定 ID 的 Toast 通知。
    pub(crate) fn dismiss_toast(cx: &mut App, id: u64) {
        let state = cx.global_mut::<Self>();
        let before = state.toasts.len();
        state.toasts.retain(|item| item.id != id);
        if state.toasts.len() != before {
            cx.refresh_windows();
        }
    }
}

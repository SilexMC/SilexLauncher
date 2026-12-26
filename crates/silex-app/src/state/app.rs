//! 全局应用状态中枢（路由、语言、主题、配置与子域 Entity 协调）。

use std::sync::Arc;

use gpui_kit::{AnyWindowHandle, App, AppContext, Entity, Global};
use silex_core::auth::{AccountService, AccountStore};
use silex_core::config::{AppConfig, ConfigStore, LauncherPaths};
use tokio::sync::Mutex;

use crate::i18n::{self, AppLocale};
use crate::state::accounts::{AccountStoreState, actions as account_actions};
use crate::state::downloads::DownloadStoreState;
use crate::state::downloads::community::CommunityStoreState;
use crate::state::instances::InstanceStoreState;
use crate::state::instances::resources::ResourcesStoreState;
use crate::state::instances::worlds::WorldsStoreState;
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
}

impl Global for AppState {}

#[allow(dead_code)]
impl AppState {
    /// 初始化全局状态、加载 `config.toml` 并创建各业务域实体。
    pub(crate) fn init(cx: &mut App, initial_locale: AppLocale) {
        let paths = LauncherPaths::resolve().ok();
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

        cx.set_global(Self {
            route: NavRoute::Home,
            locale: initial_locale,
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
        });

        account_actions::load_accounts(cx);
        versions.update(cx, |state, cx| {
            state.refresh_instances(initial_layout, cx);
            state.refresh_javas(cx);
        });
    }

    /// 切换顶栏主路由并刷新窗口。
    pub(crate) fn set_route(cx: &mut App, route: NavRoute) {
        let changed = {
            let state = cx.global_mut::<Self>();
            if state.route != route {
                state.route = route;
                true
            } else {
                false
            }
        };
        if changed {
            cx.refresh_windows();
        }
    }

    /// 热切换界面语言并显式刷新全部窗口（同步更新独立日志窗）。
    pub(crate) fn set_locale(cx: &mut App, locale: AppLocale) {
        cx.global_mut::<Self>().locale = locale;
        i18n::apply_locale(locale);
        cx.refresh_windows();
    }

    /// 热切换明暗主题与强调色，并刷新全部窗口。
    pub(crate) fn set_theme(cx: &mut App, mode: SilexThemeMode, accent: AccentId) {
        SilexTheme::apply(cx, mode, accent);
    }

    /// 热切换窗口级系统毛玻璃材质与背景不透明度，并刷新全部窗口。
    pub(crate) fn set_backdrop(cx: &mut App, backdrop: WindowBackdropMode, backdrop_opacity: f32) {
        SilexTheme::apply_backdrop(cx, backdrop, backdrop_opacity);
        cx.refresh_windows();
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

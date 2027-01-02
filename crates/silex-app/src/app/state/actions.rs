//! 全局应用状态辅助动作（路由快捷入口、系统内存探测、语言/主题/毛玻璃、托盘钩子、Toast 与目录打开）。

use std::path::PathBuf;

use gpui_kit::{AnyWindowHandle, App, WindowAppearance};
use silex_content::modrinth::ProjectType;
use silex_content::store::ImportExternalRequest;
use silex_core::config::{AppConfig, GlobalLaunchConfig};
use silex_core::sys::memory::SystemMemoryInfo;

use crate::app::downloads::DownloadCategory;
use crate::app::navigation::{
    self, ConfigPersistHook, FeatureHooks, InstanceBrowsePreset, LogWindowOpener, NavRoute,
    RouteTransitionHooks, SettingsSection, TrayHooks,
};
use crate::app::state::AppState;
use crate::app::toast::{ToastItem, ToastKind};
use crate::app::{preferences, services};
use crate::infra::i18n::{self, AppLocale};
use crate::ui::theme::{AccentId, SilexTheme, SilexThemeMode, WindowBackdropMode};

impl AppState {
    /// 切换顶栏主路由并刷新窗口。
    pub(crate) fn set_route(cx: &mut App, route: NavRoute) {
        Self::transition_route(cx, route, None);
    }

    /// 切换至设置页并直达指定子分区。
    pub(crate) fn open_settings_section(cx: &mut App, section: SettingsSection) {
        Self::transition_route(cx, NavRoute::Settings, Some(section));
    }

    /// 切换至设置 -> Java 分区，自动展开下载面板并高亮指定缺失的 Java 主版本。
    pub(crate) fn open_java_download_guide(cx: &mut App, required_major: u32) {
        cx.global_mut::<Self>().pending_java_download_major = Some(required_major);
        Self::transition_route(cx, NavRoute::Settings, Some(SettingsSection::Java));
    }

    /// 注册路由切换生命周期钩子（由应用壳层在初始化阶段注入）。
    pub(crate) fn set_route_hooks(cx: &mut App, hooks: RouteTransitionHooks) {
        cx.global_mut::<Self>().route_hooks = Some(hooks);
    }

    /// 注册系统托盘操作钩子（由应用壳层在初始化阶段注入）。
    pub(crate) fn set_tray_hooks(cx: &mut App, hooks: TrayHooks) {
        cx.global_mut::<Self>().tray_hooks = Some(hooks);
    }

    /// 注册跨业务切片导航与协同动作钩子（由应用壳层在初始化阶段注入）。
    pub(crate) fn set_feature_hooks(cx: &mut App, hooks: FeatureHooks) {
        cx.global_mut::<Self>().feature_hooks = Some(hooks);
    }

    /// 调用已注册的跨切片钩子，以 QuickPlay 方式启动指定实例的单人世界存档。
    pub(crate) fn launch_world(cx: &mut App, instance_id: &str, world_folder: String) {
        if let Some(hooks) = cx.global::<Self>().feature_hooks {
            (hooks.launch_world)(cx, instance_id, world_folder);
        }
    }

    /// 调用已注册的跨切片钩子，导入本地 `.mrpack` 整合包文件为独立实例。
    pub(crate) fn import_mrpack(cx: &mut App, path: PathBuf, instance_name: Option<String>) {
        if let Some(hooks) = cx.global::<Self>().feature_hooks {
            (hooks.import_mrpack)(cx, path, instance_name);
        }
    }

    /// 调用已注册的跨切片钩子，导入外部游戏目录并自动补全运行环境。
    pub(crate) fn import_external_dir(cx: &mut App, req: ImportExternalRequest) {
        if let Some(hooks) = cx.global::<Self>().feature_hooks {
            (hooks.import_external_dir)(cx, req);
        }
    }

    /// 调用已注册的跨切片钩子，跳转至下载中心并打开指定 Modrinth 社区项目详情页。
    pub(crate) fn open_community_project(
        cx: &mut App,
        category: DownloadCategory,
        project_type: ProjectType,
        project_id: String,
    ) {
        if let Some(hooks) = cx.global::<Self>().feature_hooks {
            (hooks.open_community_project)(cx, category, project_type, project_id);
        }
    }

    /// 调用已注册的跨切片钩子，跳转至下载中心并按当前实例预设社区检索筛选条件。
    pub(crate) fn browse_instance_community(
        cx: &mut App,
        category: DownloadCategory,
        project_type: ProjectType,
        preset: Option<InstanceBrowsePreset>,
    ) {
        if let Some(hooks) = cx.global::<Self>().feature_hooks {
            (hooks.browse_instance_community)(cx, category, project_type, preset);
        }
    }

    /// 注册全局配置异步持久化回调（由应用壳层在初始化阶段注入）。
    pub(crate) fn set_config_persister(cx: &mut App, persister: ConfigPersistHook) {
        cx.global_mut::<Self>().config_persister = Some(persister);
    }

    /// 通过已注册的持久化钩子更新全局配置并异步写盘。
    pub(crate) fn update_config(cx: &mut App, mutate: impl FnOnce(&mut AppConfig) + 'static) {
        Self::persist_config_change(cx, mutate);
    }

    fn persist_config_change(cx: &mut App, mutate: impl FnOnce(&mut AppConfig) + 'static) {
        if let Some(persister) = cx.global::<Self>().config_persister {
            persister(cx, Box::new(mutate));
        } else {
            mutate(&mut cx.global_mut::<Self>().config);
            cx.refresh_windows();
        }
    }

    /// 调用已注册的托盘钩子将主窗口收纳至系统托盘。
    pub(crate) fn hide_to_tray(cx: &mut App) {
        if let Some(hooks) = cx.try_global::<Self>().and_then(|s| s.tray_hooks) {
            (hooks.hide_to_tray)(cx);
        }
    }

    /// 查询当前是否处于系统托盘状态。
    pub(crate) fn is_in_tray(cx: &App) -> bool {
        cx.try_global::<Self>()
            .and_then(|s| s.tray_hooks)
            .is_some_and(|hooks| (hooks.is_in_tray)(cx))
    }

    /// 调用已注册的托盘钩子从系统托盘恢复主窗口。
    pub(crate) fn restore_from_tray(cx: &mut App) {
        if let Some(hooks) = cx.try_global::<Self>().and_then(|s| s.tray_hooks) {
            (hooks.restore_from_tray)(cx);
        }
    }

    /// 获取带 2 秒节流缓存的本机物理内存探测快照。
    pub(crate) fn cached_system_memory(cx: &mut App) -> Option<SystemMemoryInfo> {
        preferences::cached_system_memory(&mut cx.global_mut::<Self>().sys_memory_cache)
    }

    /// 根据实例覆写、全局启动配置与本机内存探测，解析当前生效的游戏最大内存（MiB）。
    pub(crate) fn resolve_effective_max_memory_mb(
        instance_override_mb: Option<u32>,
        launch_cfg: &GlobalLaunchConfig,
        sys_memory: Option<SystemMemoryInfo>,
    ) -> u32 {
        preferences::resolve_effective_max_memory_mb(instance_override_mb, launch_cfg, sys_memory)
    }

    /// 热切换界面语言、持久化至 `config.toml` 并显式刷新全部窗口（同步更新独立日志窗）。
    pub(crate) fn set_locale(cx: &mut App, locale: AppLocale) {
        cx.global_mut::<Self>().locale = locale;
        i18n::apply_locale(locale);
        Self::persist_config_change(cx, move |cfg| cfg.locale = Some(locale.code().to_owned()));
    }

    /// 热切换明暗主题与强调色、持久化至 `config.toml` 并刷新全部窗口。
    pub(crate) fn set_theme(cx: &mut App, mode: SilexThemeMode, accent: AccentId) {
        preferences::apply_theme(cx, mode, accent);
        Self::persist_config_change(cx, move |cfg| {
            cfg.theme.mode = mode.to_config();
            cfg.theme.accent = accent.id().to_owned();
        });
    }

    /// 切换「跟随系统主题」开关并持久化至 `config.toml`；开启时立即同步当前系统外观，关闭时恢复手动模式。
    pub(crate) fn set_follow_system_theme(
        cx: &mut App,
        follow: bool,
        system_appearance: WindowAppearance,
    ) {
        let configured_mode = cx.global::<Self>().config.theme.mode;
        preferences::apply_follow_system_theme(cx, follow, system_appearance, configured_mode);
        Self::persist_config_change(cx, move |cfg| cfg.theme.follow_system = follow);
    }

    /// 若当前启用了「跟随系统主题」，按操作系统窗口外观实时同步明暗模式（不触发写盘）。
    pub(crate) fn sync_system_theme_if_following(
        cx: &mut App,
        system_appearance: WindowAppearance,
    ) {
        let follow_system = cx.global::<Self>().config.theme.follow_system;
        preferences::sync_system_theme_if_following(cx, follow_system, system_appearance);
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
        let opacity_percent = preferences::apply_backdrop(cx, backdrop, backdrop_opacity);
        Self::persist_config_change(cx, move |cfg| {
            cfg.theme.backdrop = backdrop.to_config();
            cfg.theme.backdrop_opacity_percent = opacity_percent;
        });
    }

    /// 记录或清理独立日志窗口句柄。
    pub(crate) fn set_log_window(cx: &mut App, handle: Option<AnyWindowHandle>) {
        cx.global_mut::<Self>().log_window = handle;
    }

    /// 注册独立日志窗口打开或聚焦回调（由应用壳层在初始化阶段注入）。
    pub(crate) fn set_log_window_opener(cx: &mut App, opener: LogWindowOpener) {
        cx.global_mut::<Self>().log_window_opener = Some(opener);
    }

    /// 调用已注册的回调打开或聚焦独立日志窗口。
    pub(crate) fn open_log_window(cx: &mut App) {
        let opener = cx.global::<Self>().log_window_opener;
        navigation::invoke_log_window_opener(cx, opener);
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

        let ttl = kind.default_ttl();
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
        services::open_folder(path);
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

//! 主导航路由、设置分区枚举与跨层依赖倒置钩子契约。

use std::path::PathBuf;

use gpui_kit::App;
use silex_content::modrinth::ProjectType;
use silex_content::store::ImportExternalRequest;
use silex_core::config::AppConfig;

use crate::app::downloads::DownloadCategory;

/// 顶栏 4 项纯净二字主路由。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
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

/// 全局设置页左侧 7 项分类导航。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum SettingsSection {
    /// 通用（游戏目录、全局资源库统计与启动器日志）。
    #[default]
    General,
    /// 下载（游戏资源与社区资源获取行为）。
    Download,
    /// 语言（启动器语言与游戏语言）。
    Language,
    /// 性能（全局内存策略与高级启动选项）。
    Performance,
    /// Java（自动探测列表与手动导入验证）。
    Java,
    /// 主题（外观模式与强调色）。
    Theme,
    /// 关于（版本信息、MIT 协议与技术栈致谢）。
    About,
    /// 更新（手动检查 GitHub Releases 并下载更新）。
    Update,
}

/// 独立日志窗口打开或聚焦回调函数签名（由壳层在启动引导阶段注入）。
pub(crate) type LogWindowOpener = fn(&mut App);

/// 全局配置异步持久化回调函数签名（由壳层在启动引导阶段注入）。
pub(crate) type ConfigPersistHook = fn(&mut App, Box<dyn FnOnce(&mut AppConfig)>);

/// 路由切换生命周期钩子集合（由壳层在启动引导阶段注入，用于裁剪离页缓存或预热图标）。
#[derive(Clone, Copy)]
pub(crate) struct RouteTransitionHooks {
    pub(crate) on_leave: fn(&mut App, NavRoute),
    pub(crate) on_enter: fn(&mut App, NavRoute),
}

/// 系统托盘操作钩子集合（由壳层在启动引导阶段注入，避免业务切片反向依赖 `shell/`）。
#[derive(Clone, Copy)]
pub(crate) struct TrayHooks {
    pub(crate) hide_to_tray: fn(&mut App),
    pub(crate) is_in_tray: fn(&App) -> bool,
    pub(crate) restore_from_tray: fn(&mut App),
}

/// 实例页发起社区浏览时携带的目标实例预设筛选上下文。
pub(crate) struct InstanceBrowsePreset {
    pub(crate) instance_id: String,
    pub(crate) mc_version: String,
    pub(crate) loader_slug: Option<String>,
}

/// 跨业务切片导航与协同动作钩子集合（由壳层在启动引导阶段注入，保证基础切片不反向依赖上层切片）。
#[derive(Clone, Copy)]
pub(crate) struct FeatureHooks {
    /// 启动指定实例并直达单人世界存档（QuickPlay）。
    pub(crate) launch_world: fn(&mut App, &str, String),
    /// 导入本地 `.mrpack` 整合包文件为独立实例。
    pub(crate) import_mrpack: fn(&mut App, PathBuf, Option<String>),
    /// 导入外部游戏目录为独立实例并自动补全原版与加载器运行环境。
    pub(crate) import_external_dir: fn(&mut App, ImportExternalRequest),
    /// 跳转至下载中心并打开指定 Modrinth 社区项目详情页。
    pub(crate) open_community_project: fn(&mut App, DownloadCategory, ProjectType, String),
    /// 跳转至下载中心并按当前实例预设社区检索筛选条件。
    pub(crate) browse_instance_community:
        fn(&mut App, DownloadCategory, ProjectType, Option<InstanceBrowsePreset>),
}

/// 调用已注册的回调打开或聚焦独立日志窗口。
pub(crate) fn invoke_log_window_opener(cx: &mut App, opener: Option<LogWindowOpener>) {
    if let Some(open) = opener {
        open(cx);
    } else {
        tracing::warn!("log window opener has not been registered");
    }
}

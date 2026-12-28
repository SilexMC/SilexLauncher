//! 下载中心垂直切片：Minecraft 原版清单、四大 Mod Loader 安装、下载任务队列与页面视图。

pub(crate) mod core;
mod init;
mod install_confirm;
pub(crate) mod loader;
mod manifest_groups;
mod minecraft;
mod page;
mod tasks;

use gpui_kit::{App, AppContext, Entity, Global};

pub(crate) use self::core::{
    ContentTaskSpec, DownloadCategory, DownloadStoreState, DownloadTaskItem, DownloadTaskStage,
    DownloadTaskStatus, actions,
};
pub(crate) use self::loader::InstallTaskEvent;
#[allow(unused_imports)]
pub(crate) use self::loader::LoaderInstallSelection;
pub(crate) use self::page::{COMMUNITY_SORT_OPTIONS, DownloadsPage, ManifestAccordions};

/// 注册在 GPUI `Global` 中的下载中心状态实体句柄。
pub(crate) struct DownloadStoreGlobal {
    pub(crate) store: Entity<DownloadStoreState>,
}

impl Global for DownloadStoreGlobal {}

impl DownloadStoreGlobal {
    /// 初始化全局下载中心状态实体并注册至 GPUI `Global`。
    pub(crate) fn init(cx: &mut App) {
        let store = cx.new(|_| DownloadStoreState::new());
        cx.set_global(Self { store });
    }

    /// 获取共享 `Entity<DownloadStoreState>` 克隆。
    pub(crate) fn entity(cx: &App) -> Entity<DownloadStoreState> {
        cx.global::<Self>().store.clone()
    }
}

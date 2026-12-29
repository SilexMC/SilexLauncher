//! 全局下载中心状态实体、任务队列与原版清单/Loader 共享数据模型（L2 应用内核层）。

pub(crate) mod loader;
pub(crate) mod store;
pub(crate) mod task;

use gpui_kit::{App, AppContext, Entity, Global};

pub(crate) use self::loader::InstallTaskEvent;
pub use self::store::available_mc_versions;
pub(crate) use self::store::{ContentTaskSpec, DownloadCategory, DownloadStoreState};
pub(crate) use self::task::{DownloadTaskItem, DownloadTaskStage, DownloadTaskStatus};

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

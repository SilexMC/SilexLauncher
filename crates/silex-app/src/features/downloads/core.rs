//! 下载中心核心状态、任务模型与异步下载动作子模块。

pub(crate) mod actions;
pub(crate) mod store;
pub(crate) mod task;

pub(crate) use store::{ContentTaskSpec, DownloadCategory, DownloadStoreState};
pub(crate) use task::{DownloadTaskItem, DownloadTaskStage, DownloadTaskStatus};

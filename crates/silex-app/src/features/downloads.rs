//! 下载中心垂直切片：Minecraft 原版清单、四大 Mod Loader 安装、下载任务队列与页面视图。

pub(crate) mod core;
mod init;
mod install_confirm;
pub(crate) mod loader;
mod manifest_groups;
mod minecraft;
mod page;
mod tasks;

pub(crate) use self::core::actions;
pub(crate) use self::page::{DownloadsPage, ManifestAccordions};
pub(crate) use crate::app::downloads::{
    DownloadCategory, DownloadStoreGlobal, DownloadStoreState, DownloadTaskItem, DownloadTaskStage,
    DownloadTaskStatus,
};

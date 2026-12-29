//! 四大 Mod Loader 安装动作与视图入口（核心选型与事件模型位于 `crate::app::downloads::loader`）。

pub(crate) mod actions;
pub(crate) mod drawer;
mod exec;
pub(crate) mod picker;

pub(crate) use crate::app::downloads::loader::{
    CONFIGURABLE_LOADERS, LoaderListSlot, loader_display_name,
};
pub use crate::app::downloads::loader::{
    InstallTaskEvent, LoaderCompatNote, LoaderInstallSelection,
};

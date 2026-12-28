//! 会话垂直切片：一键启动管线、跨窗口共享实时脱敏日志与独立日志窗口。

pub(crate) mod launch;
mod log_toolbar;
pub(crate) mod log_window;
pub(crate) mod logs_store;
mod prepare;
pub(crate) mod prepare_runtime;

use gpui_kit::{App, AppContext, Entity, Global};

pub(crate) use launch::{
    cancel_or_kill_launch, focus_log_window_or_toast, start_launch, start_launch_world,
};
pub(crate) use log_window::open_or_focus_log_window;
pub(crate) use logs_store::LogStore;
pub(crate) use prepare_runtime::localize_core_error;

/// 注册在 GPUI `Global` 中的跨窗口共享脱敏日志实体句柄。
pub(crate) struct LogStoreGlobal {
    pub(crate) store: Entity<LogStore>,
}

impl Global for LogStoreGlobal {}

impl LogStoreGlobal {
    /// 初始化全局脱敏日志实体并注册至 GPUI `Global`。
    pub(crate) fn init(cx: &mut App) {
        let store = cx.new(|_| LogStore::new());
        cx.set_global(Self { store });
    }

    /// 获取共享 `Entity<LogStore>` 克隆。
    pub(crate) fn entity(cx: &App) -> Entity<LogStore> {
        cx.global::<Self>().store.clone()
    }
}

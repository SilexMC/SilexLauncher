//! `silex-app` 窗口壳层与顶层路由模块。

mod header;
pub(crate) mod overlays;
mod shell;
mod window_controls;

pub(crate) use shell::LauncherShell;

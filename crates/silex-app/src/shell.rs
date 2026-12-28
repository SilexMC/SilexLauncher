//! L4 应用壳层：启动引导、主窗口壳层、顶部导航栏、窗口控制与系统托盘。

pub(crate) mod bootstrap;
mod header;
mod launcher_shell;
pub(crate) mod tray;
#[cfg(target_os = "windows")]
mod tray_windows;
mod window_controls;

pub(crate) use launcher_shell::LauncherShell;

//! `silex-app`：SilexLauncher 桌面应用核心库（基于 GPUI + `gpui-kit`）。

mod app;
mod features;
mod infra;
mod shell;
mod ui;

rust_i18n::i18n!("locales", fallback = "zh-CN");

/// 启动 SilexLauncher 桌面应用并进入 GPUI 事件循环。
pub fn run() {
    shell::bootstrap::run();
}

#[cfg(test)]
#[path = "../tests/unit/mod.rs"]
mod tests;

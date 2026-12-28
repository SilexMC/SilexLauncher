//! `silex-app`：SilexLauncher 桌面应用二进制入口。

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

/// 默认使用 mimalloc 作为桌面端全局 Rust 堆分配器，降低高频小对象分配碎片并加快空闲页归还操作系统。
#[cfg(not(feature = "dhat-heap"))]
#[global_allocator]
static GLOBAL: mimalloc::MiMalloc = mimalloc::MiMalloc;

/// 启用 `dhat-heap` 特性时切换为 DHAT 采样分配器，用于收集堆内存峰值与调用栈热点。
#[cfg(feature = "dhat-heap")]
#[global_allocator]
static GLOBAL: dhat::Alloc = dhat::Alloc;

fn main() {
    silex_app::run();
}

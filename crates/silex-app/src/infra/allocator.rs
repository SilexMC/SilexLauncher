//! 进程级堆分配器调优与空闲页回收封装（与 `dhat-heap` 严格互斥）。
//!
//! 默认构建下使用 `mimalloc 3.7` 提供的安全封装接口主动缩短空闲页滞留时间，
//! 并在离页裁剪或窗口隐藏后触发 `VirtualFree(MEM_DECOMMIT)`，促使 Windows
//! `Private WS` 与提交内存及时回落。

/// 冷启动阶段配置 `mimalloc` 空闲页归还策略（须在 `main()` 入口尽早调用）。
///
/// 启用 `dhat-heap` 特性时为空操作，避免干扰 DHAT 堆采样器。
pub(crate) fn configure_on_startup() {
    #[cfg(not(feature = "dhat-heap"))]
    {
        use mimalloc::sys;
        // 确保 Windows 下 purge 走 MEM_DECOMMIT，直接回落 Private WS 与 Commit。
        mimalloc::option_set_enabled(sys::mi_option_purge_decommits, true);
        // 缩短常规空闲页归还延迟：200ms * 2 = 400ms（默认 1000ms * 4 = 4000ms）。
        mimalloc::option_set(sys::mi_option_purge_delay, 200);
        mimalloc::option_set(sys::mi_option_arena_purge_mult, 2);
    }
}

/// 尝试将空闲堆页归还给操作系统。
///
/// - `force = false`：轻量回收（仅处理已到期 arena 与当前线程退休页）；
/// - `force = true`：强制立即 decommit 全进程可回收 arena，适合离页防抖后或窗口隐藏时。
pub(crate) fn collect(force: bool) {
    #[cfg(not(feature = "dhat-heap"))]
    {
        mimalloc::collect(force);
    }
    #[cfg(feature = "dhat-heap")]
    {
        let _ = force;
    }
}

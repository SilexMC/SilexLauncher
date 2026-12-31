//! GPUI <-> Tokio 运行时桥接层（方案 2A）。
//!
//! 借鉴 Zed 官方 `gpui_tokio` 极简设计：
//! - 应用启动时创建多线程 Tokio Runtime 并注册为 GPUI `Global`；
//! - `spawn` 将异步任务派发给 Tokio 线程池，同时返回 GPUI `Task`；
//! - 借助 [`AbortOnDrop`] 包装，当 GPUI `Task` 被丢弃或取消时自动 `abort` 对应 Tokio 任务；
//! - 退出时带超时优雅关闭运行时，防止残留后台协程阻塞进程退出。

pub(crate) mod throttle;

use std::future::Future;
use std::pin::Pin;
use std::task::{Context as TaskContext, Poll};
use std::time::Duration;

use gpui_kit::{App, Global, Task};
use tokio::runtime::{Builder, Handle, Runtime};
use tokio::task::{JoinError, JoinHandle};

/// 退出应用时等待 Tokio 后台任务收尾的最长时间。
const SHUTDOWN_TIMEOUT: Duration = Duration::from_secs(2);

/// 托管在 GPUI 全局上下文中的多线程 Tokio 运行时。
pub struct TokioRuntime {
    runtime: Option<Runtime>,
    /// Tokio 运行时句柄。
    pub handle: Handle,
}

impl Global for TokioRuntime {}

impl TokioRuntime {
    /// 创建独立的多线程 Tokio 运行时实例（收敛工作线程与阻塞线程池上限，避免翻页拉起大量闲置线程）。
    pub fn new() -> std::io::Result<Self> {
        let worker_threads = std::thread::available_parallelism()
            .map(|n| n.get().clamp(2, 4))
            .unwrap_or(4);
        let runtime = Builder::new_multi_thread()
            .worker_threads(worker_threads)
            .max_blocking_threads(8)
            .thread_keep_alive(Duration::from_secs(5))
            .enable_all()
            .thread_name("silex-tokio")
            .build()?;
        let handle = runtime.handle().clone();
        Ok(Self {
            runtime: Some(runtime),
            handle,
        })
    }

    /// 初始化并将 [`TokioRuntime`] 注册进 GPUI 全局状态。
    pub(crate) fn init(cx: &mut App) -> std::io::Result<()> {
        let runtime = Self::new()?;
        cx.set_global(runtime);
        Ok(())
    }

    /// 获取全局 Tokio 运行时句柄。
    pub(crate) fn handle(cx: &App) -> Option<Handle> {
        cx.try_global::<Self>().map(|rt| rt.handle.clone())
    }

    /// 在 Tokio 线程池中执行异步任务，并返回可与 GPUI 生命周期绑定的 [`Task`]。
    ///
    /// 若调用方丢弃返回的 [`Task`]，底层 Tokio 任务会被自动 `abort()`。
    /// 若需要派发不绑定 GPUI 实体生命周期的后台 fire-and-forget 任务，请改用 [`Self::spawn_detached`]。
    #[must_use = "丢弃返回的 Task 会经由 AbortOnDrop 立即取消底层 Tokio 任务；若无需绑定生命周期请改用 spawn_detached"]
    pub(crate) fn spawn<F, R>(cx: &App, future: F) -> Option<Task<Result<R, JoinError>>>
    where
        F: Future<Output = R> + Send + 'static,
        R: Send + 'static,
    {
        let join_handle = cx.try_global::<Self>()?.handle.spawn(future);
        Some(
            cx.background_executor()
                .spawn(AbortOnDrop::new(join_handle)),
        )
    }

    /// 在 Tokio 线程池中派发与 GPUI 实体生命周期解耦的后台任务。
    ///
    /// 该任务不经由 [`AbortOnDrop`] 包装，会在 Tokio 运行时内独立运行直至完成或应用退出关闭运行时。
    pub(crate) fn spawn_detached<F>(cx: &App, future: F)
    where
        F: Future<Output = ()> + Send + 'static,
    {
        if let Some(rt) = cx.try_global::<Self>() {
            drop(rt.handle.spawn(future));
        }
    }
}

impl Drop for TokioRuntime {
    fn drop(&mut self) {
        if let Some(runtime) = self.runtime.take() {
            runtime.shutdown_timeout(SHUTDOWN_TIMEOUT);
        }
    }
}

/// 包装 [`JoinHandle`]：若上层 Future 在完成前被丢弃，则自动取消对应的 Tokio 任务。
pub struct AbortOnDrop<T> {
    handle: Option<JoinHandle<T>>,
}

impl<T> AbortOnDrop<T> {
    /// 构造受 Drop 自动取消保护的 Tokio 任务句柄包装器。
    pub fn new(handle: JoinHandle<T>) -> Self {
        Self {
            handle: Some(handle),
        }
    }
}

impl<T> Future for AbortOnDrop<T> {
    type Output = Result<T, JoinError>;

    fn poll(mut self: Pin<&mut Self>, cx: &mut TaskContext<'_>) -> Poll<Self::Output> {
        let Some(handle) = self.handle.as_mut() else {
            return Poll::Pending;
        };
        match Pin::new(handle).poll(cx) {
            Poll::Ready(result) => {
                self.handle = None;
                Poll::Ready(result)
            }
            Poll::Pending => Poll::Pending,
        }
    }
}

impl<T> Drop for AbortOnDrop<T> {
    fn drop(&mut self) {
        if let Some(handle) = self.handle.take() {
            handle.abort();
        }
    }
}

#[cfg(test)]
#[path = "../../tests/unit/infra/runtime.rs"]
mod tests;

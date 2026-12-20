//! GPUI <-> Tokio 运行时桥接层（方案 2A）。
//!
//! 借鉴 Zed 官方 `gpui_tokio` 极简设计：
//! - 应用启动时创建多线程 Tokio Runtime 并注册为 GPUI `Global`；
//! - `spawn` 将异步任务派发给 Tokio 线程池，同时返回 GPUI `Task`；
//! - 借助 [`AbortOnDrop`] 包装，当 GPUI `Task` 被丢弃或取消时自动 `abort` 对应 Tokio 任务；
//! - 退出时带超时优雅关闭运行时，防止残留后台协程阻塞进程退出。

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
pub(crate) struct TokioRuntime {
    runtime: Option<Runtime>,
    handle: Handle,
}

impl Global for TokioRuntime {}

impl TokioRuntime {
    /// 创建独立的多线程 Tokio 运行时实例。
    pub(crate) fn new() -> std::io::Result<Self> {
        let runtime = Builder::new_multi_thread()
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
    #[allow(dead_code)]
    pub(crate) fn handle(cx: &App) -> Option<Handle> {
        cx.try_global::<Self>().map(|rt| rt.handle.clone())
    }

    /// 在 Tokio 线程池中执行异步任务，并返回可与 GPUI 生命周期绑定的 [`Task`]。
    ///
    /// 若调用方丢弃返回的 [`Task`]，底层 Tokio 任务会被自动 `abort()`。
    #[allow(dead_code)]
    pub(crate) fn spawn<F, R>(cx: &App, future: F) -> Option<Task<Result<R, JoinError>>>
    where
        F: Future<Output = R> + Send + 'static,
        R: Send + 'static,
    {
        let handle = Self::handle(cx)?;
        let join_handle = handle.spawn(future);
        Some(
            cx.background_executor()
                .spawn(AbortOnDrop::new(join_handle)),
        )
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
struct AbortOnDrop<T> {
    handle: Option<JoinHandle<T>>,
}

impl<T> AbortOnDrop<T> {
    fn new(handle: JoinHandle<T>) -> Self {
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
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};

    use super::*;

    #[test]
    fn tokio_runtime_executes_async_work() -> std::io::Result<()> {
        let rt = TokioRuntime::new()?;
        let value = rt.handle.block_on(async {
            tokio::time::sleep(Duration::from_millis(5)).await;
            42_u32
        });
        assert_eq!(value, 42);
        Ok(())
    }

    #[test]
    fn abort_on_drop_cancels_pending_tokio_task() -> std::io::Result<()> {
        let rt = TokioRuntime::new()?;
        let completed = Arc::new(AtomicBool::new(false));
        let completed_flag = Arc::clone(&completed);

        let guard = AbortOnDrop::new(rt.handle.spawn(async move {
            tokio::time::sleep(Duration::from_secs(30)).await;
            completed_flag.store(true, Ordering::SeqCst);
        }));
        drop(guard);

        rt.handle.block_on(async {
            tokio::time::sleep(Duration::from_millis(20)).await;
        });
        assert!(!completed.load(Ordering::SeqCst));
        Ok(())
    }
}

//! 高频后台事件节流聚合通道（50–100 ms 时间片合流）。
//!
//! 用于将下载字节进度与游戏子进程高频日志流按固定时间片聚合成批次，
//! 避免高频 `cx.notify()` 拖垮 GPUI 渲染帧率。
//!
//! 注意：消费端运行在 GPUI 前台执行器上（无 Tokio Reactor），因此合流计时器
//! 必须使用 GPUI `BackgroundExecutor::timer`（或调用方注入的运行时无关计时器），
//! 禁止在 GPUI 任务中直接调用 `tokio::time::*`。

use std::future::{Future, poll_fn};
use std::pin::pin;
use std::task::Poll;
use std::time::Duration;

use gpui_kit::BackgroundExecutor;
use tokio::sync::mpsc;

/// 默认 UI 节流合流时间片（60 ms，约 16 FPS 批量刷新上限）。
pub(crate) const DEFAULT_THROTTLE_INTERVAL: Duration = Duration::from_millis(60);

/// 默认有界通道容量，防止极端日志风暴无限撑爆内存。
#[allow(dead_code)]
pub(crate) const DEFAULT_CHANNEL_CAPACITY: usize = 2048;

/// 单次合流批次允许的最大事件条数。
pub(crate) const DEFAULT_MAX_BATCH_SIZE: usize = 512;

/// 创建一对带背压的节流事件发送端与批量接收端。
#[allow(dead_code)]
pub(crate) fn throttled_channel<T>(capacity: usize) -> (ThrottledSender<T>, ThrottledReceiver<T>) {
    let cap = capacity.max(1);
    let (tx, rx) = mpsc::channel(cap);
    (ThrottledSender { tx }, ThrottledReceiver { rx })
}

/// 节流通道发送端（可跨线程克隆）。
#[derive(Debug)]
#[allow(dead_code)]
pub(crate) struct ThrottledSender<T> {
    tx: mpsc::Sender<T>,
}

impl<T> Clone for ThrottledSender<T> {
    fn clone(&self) -> Self {
        Self {
            tx: self.tx.clone(),
        }
    }
}

#[allow(dead_code)]
impl<T> ThrottledSender<T> {
    /// 非阻塞尝试投递事件；队列满或接收端关闭时返回 `false` 而不阻塞生产者。
    pub(crate) fn try_send(&self, item: T) -> bool {
        self.tx.try_send(item).is_ok()
    }

    /// 异步投递事件（在有背压需求时使用）。
    pub(crate) async fn send(&self, item: T) -> Result<(), mpsc::error::SendError<T>> {
        self.tx.send(item).await
    }

    /// 接收端是否已关闭。
    pub(crate) fn is_closed(&self) -> bool {
        self.tx.is_closed()
    }
}

/// 节流通道批量接收端。
#[derive(Debug)]
#[allow(dead_code)]
pub(crate) struct ThrottledReceiver<T> {
    rx: mpsc::Receiver<T>,
}

#[allow(dead_code)]
impl<T> ThrottledReceiver<T> {
    /// 等待首条事件到达后，在 `interval` 时间片内合流后续事件（最多 `max_batch` 条）并一次返回。
    ///
    /// 使用 GPUI [`BackgroundExecutor::timer`] 驱动时间片窗口，可在 GPUI 前台任务中安全 `.await`，
    /// 无需 Tokio Reactor 上下文。当通道已关闭且缓冲为空时返回 `None`。
    pub(crate) async fn recv_batch(
        &mut self,
        executor: &BackgroundExecutor,
        interval: Duration,
        max_batch: usize,
    ) -> Option<Vec<T>> {
        self.recv_batch_with_timer(interval, max_batch, |d| executor.timer(d))
            .await
    }

    /// 使用调用方提供的异步计时器工厂执行时间片合流（运行时无关，便于单元测试）。
    pub(crate) async fn recv_batch_with_timer<F, Fut>(
        &mut self,
        interval: Duration,
        max_batch: usize,
        mut make_timer: F,
    ) -> Option<Vec<T>>
    where
        F: FnMut(Duration) -> Fut,
        Fut: Future<Output = ()>,
    {
        let first = self.rx.recv().await?;
        let limit = max_batch.max(1);
        let mut batch = Vec::with_capacity(limit.min(64));
        batch.push(first);

        if batch.len() >= limit || interval.is_zero() {
            return Some(batch);
        }

        let mut timer_fut = pin!(make_timer(interval));
        while batch.len() < limit {
            match self.rx.try_recv() {
                Ok(item) => {
                    batch.push(item);
                    continue;
                }
                Err(mpsc::error::TryRecvError::Disconnected) => break,
                Err(mpsc::error::TryRecvError::Empty) => {}
            }

            let mut recv_fut = pin!(self.rx.recv());
            let next = poll_fn(|cx| {
                if let Poll::Ready(item) = recv_fut.as_mut().poll(cx) {
                    return Poll::Ready(Some(item));
                }
                if timer_fut.as_mut().poll(cx).is_ready() {
                    return Poll::Ready(None);
                }
                Poll::Pending
            })
            .await;

            match next {
                Some(Some(item)) => batch.push(item),
                Some(None) | None => break,
            }
        }

        Some(batch)
    }

    /// 立即同步排空当前队列中至多 `max_batch` 条待处理事件。
    pub(crate) fn try_drain_batch(&mut self, max_batch: usize) -> Vec<T> {
        let limit = max_batch.max(1);
        let mut batch = Vec::new();
        while batch.len() < limit {
            match self.rx.try_recv() {
                Ok(item) => batch.push(item),
                Err(_) => break,
            }
        }
        batch
    }
}

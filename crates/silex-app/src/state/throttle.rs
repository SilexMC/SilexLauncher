//! 高频后台事件节流聚合通道（50–100 ms 时间片合流）。
//!
//! 用于将下载字节进度与游戏子进程高频日志流在后台 Tokio 线程按固定时间片聚合成批次，
//! 避免高频 `cx.notify()` 拖垮 GPUI 渲染帧率。

use std::time::Duration;

use tokio::sync::mpsc;
use tokio::time::Instant;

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
    /// 当通道已关闭且缓冲为空时返回 `None`。
    pub(crate) async fn recv_batch(
        &mut self,
        interval: Duration,
        max_batch: usize,
    ) -> Option<Vec<T>> {
        let first = self.rx.recv().await?;
        let limit = max_batch.max(1);
        let mut batch = Vec::with_capacity(limit.min(64));
        batch.push(first);

        if batch.len() >= limit {
            return Some(batch);
        }

        let deadline = Instant::now() + interval;
        while batch.len() < limit {
            match self.rx.try_recv() {
                Ok(item) => {
                    batch.push(item);
                    continue;
                }
                Err(mpsc::error::TryRecvError::Disconnected) => break,
                Err(mpsc::error::TryRecvError::Empty) => {}
            }

            let now = Instant::now();
            if now >= deadline {
                break;
            }
            match tokio::time::timeout_at(deadline, self.rx.recv()).await {
                Ok(Some(item)) => batch.push(item),
                Ok(None) | Err(_) => break,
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

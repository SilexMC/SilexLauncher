//! 弱网自适应并发控制器（基于 AIMD：加性增、乘性减）。
//!
//! 用于下载引擎等并发网络场景：在网络稳定时逐步恢复并发度，在遭遇超时、限流或连接抖动时
//! 快速乘性回退并发上限，并通过冷却期防止并发请求同时失败导致的瞬时连砍。

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use tokio::sync::Notify;
use tokio_util::sync::CancellationToken;

use crate::error::{CoreError, Result};

/// 默认最小并发下限（实际下限会钳制到 `max_concurrency.min(2).max(1)`）。
const DEFAULT_MIN_CONCURRENCY: usize = 2;

/// 默认乘性减冷却期（防止并发请求同时失败时瞬间多次腰斩）。
const DEFAULT_SHRINK_COOLDOWN: Duration = Duration::from_secs(1);

/// 默认加性增所需的连续成功次数阈值。
const DEFAULT_GROW_SUCCESS_THRESHOLD: u32 = 4;

/// 自适应并发控制器的内部可变状态。
#[derive(Debug)]
struct AdaptiveState {
    /// 当前允许的最大在途并发数。
    target: usize,
    /// 当前已占用的在途并发数。
    in_flight: usize,
    /// 当前连续成功计数（达到阈值后触发并发上限 +1）。
    success_streak: u32,
    /// 最近一次执行乘性减的时间戳。
    last_shrink: Option<Instant>,
}

/// 自适应并发控制器的共享核心结构。
#[derive(Debug)]
struct AdaptiveInner {
    min_concurrency: usize,
    max_concurrency: usize,
    shrink_cooldown: Duration,
    grow_success_threshold: u32,
    state: Mutex<AdaptiveState>,
    notify: Notify,
}

impl AdaptiveInner {
    /// 获取内部状态锁（若发生锁毒化则直接恢复底层状态）。
    fn lock_state(&self) -> MutexGuard<'_, AdaptiveState> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// 尝试非阻塞占用一个并发槽位；若当前在途数低于目标上限则递增并返回 `true`。
    fn try_acquire_slot(&self) -> bool {
        let mut state = self.lock_state();
        if state.in_flight < state.target {
            state.in_flight += 1;
            true
        } else {
            false
        }
    }
}

/// 基于 AIMD（加性增、乘性减）的弱网自适应并发控制器。
///
/// 通过 [`Clone`] 共享同一底层并发配额与状态机；每次并发任务执行前调用 [`Self::acquire`]
/// 获取 [`AdaptivePermit`]，任务结束后依据结果调用 [`Self::record_success`] 或
/// [`Self::record_congestion`] 反馈网络状况。
#[derive(Debug, Clone)]
pub struct AdaptiveConcurrency {
    inner: Arc<AdaptiveInner>,
}

impl AdaptiveConcurrency {
    /// 使用默认 AIMD 参数创建自适应并发控制器。
    ///
    /// - 最大并发上限至少为 `1`；
    /// - 最小并发下限自动钳制为 `max_concurrency.min(2).max(1)`；
    /// - 默认缩容冷却期为 1 秒，连续成功 4 次后并发上限 +1。
    pub fn new(max_concurrency: usize) -> Self {
        let max_concurrency = max_concurrency.max(1);
        let min_concurrency = max_concurrency.clamp(1, DEFAULT_MIN_CONCURRENCY);
        Self::with_settings(
            min_concurrency,
            max_concurrency,
            DEFAULT_SHRINK_COOLDOWN,
            DEFAULT_GROW_SUCCESS_THRESHOLD,
        )
    }

    /// 使用自定义参数创建自适应并发控制器。
    ///
    /// `max_concurrency` 至少为 `1`，`min_concurrency` 会被钳制到 `[1, max_concurrency]`，
    /// `grow_success_threshold` 至少为 `1`。
    pub fn with_settings(
        min_concurrency: usize,
        max_concurrency: usize,
        shrink_cooldown: Duration,
        grow_success_threshold: u32,
    ) -> Self {
        let max_concurrency = max_concurrency.max(1);
        let min_concurrency = min_concurrency.clamp(1, max_concurrency);
        let grow_success_threshold = grow_success_threshold.max(1);

        Self {
            inner: Arc::new(AdaptiveInner {
                min_concurrency,
                max_concurrency,
                shrink_cooldown,
                grow_success_threshold,
                state: Mutex::new(AdaptiveState {
                    target: max_concurrency,
                    in_flight: 0,
                    success_streak: 0,
                    last_shrink: None,
                }),
                notify: Notify::new(),
            }),
        }
    }

    /// 异步申请一个并发许可；若当前已达并发上限则阻塞等待，支持取消令牌中断。
    ///
    /// 返回的 [`AdaptivePermit`] 在离开作用域时自动归还在途并发计数并唤醒等待者。
    pub async fn acquire(&self, cancel: &CancellationToken) -> Result<AdaptivePermit> {
        loop {
            let notified = self.inner.notify.notified();
            tokio::pin!(notified);
            // 先向 Notify 注册等待槽位再检查状态，避免释放/扩容通知发生在检查与等待之间造成丢唤醒。
            let _already_notified: bool = notified.as_mut().enable();

            if cancel.is_cancelled() {
                return Err(CoreError::Cancelled);
            }

            if self.inner.try_acquire_slot() {
                return Ok(AdaptivePermit {
                    inner: Arc::clone(&self.inner),
                });
            }

            tokio::select! {
                biased;
                () = cancel.cancelled() => return Err(CoreError::Cancelled),
                () = &mut notified => {}
            }
        }
    }

    /// 记录一次成功请求，连续成功达到阈值后将并发上限加性递增 1（不超过 `max_concurrency`）。
    pub fn record_success(&self) {
        let should_notify = {
            let mut state = self.inner.lock_state();
            if state.target < self.inner.max_concurrency {
                state.success_streak = state.success_streak.saturating_add(1);
                if state.success_streak >= self.inner.grow_success_threshold {
                    state.target += 1;
                    state.success_streak = 0;
                    true
                } else {
                    false
                }
            } else {
                state.success_streak = 0;
                false
            }
        };

        if should_notify {
            self.inner.notify.notify_waiters();
        }
    }

    /// 记录一次网络拥塞（超时、限流或连接异常），重置连续成功计数并在冷却期外将并发上限减半。
    pub fn record_congestion(&self) {
        let mut state = self.inner.lock_state();
        state.success_streak = 0;
        let now = Instant::now();
        let cooldown_elapsed = state
            .last_shrink
            .is_none_or(|last| now.saturating_duration_since(last) >= self.inner.shrink_cooldown);
        if cooldown_elapsed {
            state.target = (state.target / 2).max(self.inner.min_concurrency);
            state.last_shrink = Some(now);
        }
    }

    /// 返回当前生效的并发上限。
    pub fn current_limit(&self) -> usize {
        self.inner.lock_state().target
    }

    /// 返回当前正在执行（已持有许可）的在途并发数。
    pub fn in_flight(&self) -> usize {
        self.inner.lock_state().in_flight
    }
}

/// 自适应并发许可凭证。
///
/// 持有期间占用 1 个在途并发槽位；[`Drop`] 时自动递减在途计数并唤醒一个等待者。
#[derive(Debug)]
pub struct AdaptivePermit {
    inner: Arc<AdaptiveInner>,
}

impl Drop for AdaptivePermit {
    fn drop(&mut self) {
        {
            let mut state = self.inner.lock_state();
            state.in_flight = state.in_flight.saturating_sub(1);
        }
        self.inner.notify.notify_one();
    }
}

#[cfg(test)]
#[path = "../../tests/unit/net/adaptive.rs"]
mod tests;

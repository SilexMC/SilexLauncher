//! 流式下载低速假死检测与 HTTP `Content-Range` 校验原语。
//!
//! 为 `silex-core` 下载器与 `silex-content` 社区/整合包下载提供统一的弱网低速保护
//! 与断点续传响应头解析，避免重复实现。

use std::time::{Duration, Instant};

/// 默认低速检测初始宽限期（建立流后的前 15 秒不做低速判定，给弱网 TCP 慢启动留出缓冲）。
const DEFAULT_STALL_GRACE_PERIOD: Duration = Duration::from_secs(15);

/// 默认吞吐量采样统计窗口时长（10 秒）。
const DEFAULT_STALL_WINDOW: Duration = Duration::from_secs(10);

/// 默认最低允许吞吐速率（4 KiB/s）；低于该速率持续满一个窗口即判定为低速假死。
const DEFAULT_MIN_BYTES_PER_SEC: u64 = 4 * 1024;

/// 低速假死检测配置参数。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StallGuardConfig {
    /// 启动流式读取后的初始宽限期，宽限期内不触发低速判定。
    pub grace_period: Duration,
    /// 吞吐量采样统计窗口时长。
    pub window: Duration,
    /// 允许的最低平均字节速率（字节/秒）；设为 `0` 表示关闭低速检测。
    pub min_bytes_per_sec: u64,
}

impl Default for StallGuardConfig {
    fn default() -> Self {
        Self {
            grace_period: DEFAULT_STALL_GRACE_PERIOD,
            window: DEFAULT_STALL_WINDOW,
            min_bytes_per_sec: DEFAULT_MIN_BYTES_PER_SEC,
        }
    }
}

/// 单连接流式下载低速假死检测器。
#[derive(Debug, Clone)]
pub struct StallGuard {
    config: StallGuardConfig,
    started_at: Instant,
    window_start: Instant,
    window_bytes: u64,
}

impl StallGuard {
    /// 以当前时刻作为起点构造低速检测器。
    pub fn new(config: StallGuardConfig) -> Self {
        Self::new_at(config, Instant::now())
    }

    /// 以指定时刻作为起点构造低速检测器（便于确定性单元测试）。
    pub fn new_at(config: StallGuardConfig, now: Instant) -> Self {
        Self {
            config,
            started_at: now,
            window_start: now,
            window_bytes: 0,
        }
    }

    /// 返回当前低速检测是否启用。
    pub fn is_enabled(&self) -> bool {
        self.config.min_bytes_per_sec > 0 && !self.config.window.is_zero()
    }

    /// 返回下一次需要检查低速状态的目标时刻；若未启用则返回 `None`。
    pub fn next_check_deadline(&self) -> Option<Instant> {
        if !self.is_enabled() {
            return None;
        }
        let grace_deadline = self.started_at + self.config.grace_period;
        let window_deadline = self.window_start + self.config.window;
        Some(grace_deadline.max(window_deadline))
    }

    /// 记录新到达的字节数，并在窗口到期时评估是否发生低速假死。
    ///
    /// 返回 `Some(actual_bytes_per_sec)` 表示触发低速假死；返回 `None` 表示健康。
    pub fn record_bytes_at(&mut self, bytes: u64, now: Instant) -> Option<u64> {
        self.window_bytes = self.window_bytes.saturating_add(bytes);
        self.check_at(now)
    }

    /// 在指定时刻检查当前采样窗口是否已到期且速率低于阈值。
    ///
    /// 若窗口到期且速率达标，会自动重置窗口开始下一周期统计；
    /// 若窗口到期但仍处于初始宽限期内，则顺延重置窗口而不误报。
    pub fn check_at(&mut self, now: Instant) -> Option<u64> {
        if !self.is_enabled() {
            return None;
        }
        let total_elapsed = now.saturating_duration_since(self.started_at);
        let window_elapsed = now.saturating_duration_since(self.window_start);
        if total_elapsed < self.config.grace_period {
            // 宽限期内若窗口已满则滚动重置，确保宽限期结束后只考核最近窗口
            if window_elapsed >= self.config.window {
                self.window_start = now;
                self.window_bytes = 0;
            }
            return None;
        }
        if window_elapsed < self.config.window {
            return None;
        }

        let elapsed_secs = window_elapsed.as_secs_f64();
        let bytes_per_sec = if elapsed_secs > 0.0 {
            (self.window_bytes as f64 / elapsed_secs) as u64
        } else {
            u64::MAX
        };

        if bytes_per_sec < self.config.min_bytes_per_sec {
            return Some(bytes_per_sec);
        }

        self.window_start = now;
        self.window_bytes = 0;
        None
    }
}

/// 解析 HTTP `Content-Range` 响应头中的起始字节偏移量。
///
/// 仅接受标准 `bytes <start>-<end>/<total_or_star>` 格式且满足 `start <= end`，
/// 其余格式（如 `bytes */1234` 或非 `bytes` 单位）一律返回 `None`。
pub fn parse_content_range_start(header_value: &str) -> Option<u64> {
    let trimmed = header_value.trim();
    let rest = trimmed.strip_prefix("bytes ")?.trim_start();
    let (range_part, _total_part) = rest.split_once('/')?;
    if range_part == "*" {
        return None;
    }
    let (start_str, end_str) = range_part.split_once('-')?;
    let start = start_str.parse::<u64>().ok()?;
    let end = end_str.parse::<u64>().ok()?;
    if start > end {
        return None;
    }
    Some(start)
}

#[cfg(test)]
#[path = "../../tests/unit/net/stream_guard.rs"]
mod tests;

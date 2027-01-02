//! 镜像源健康追踪器（熔断冷却 + EMA 延迟感知排序）。

use std::collections::HashMap;
use std::time::{Duration, Instant};

use url::Url;

/// HTTP 429 限流触发的立即冷却时长。
pub(super) const RATE_LIMIT_COOLDOWN: Duration = Duration::from_secs(45);

/// 普通失败触发熔断冷却的连续失败门槛次数。
pub(super) const FAILURE_COOLDOWN_THRESHOLD: u32 = 3;

/// 普通失败达到熔断门槛时触发的基础冷却时长。
pub(super) const BASE_FAILURE_COOLDOWN: Duration = Duration::from_secs(15);

/// 普通连续失败指数退避冷却上限。
pub(super) const MAX_FAILURE_COOLDOWN: Duration = Duration::from_secs(120);

/// 延迟指数移动平均（EMA）平滑系数。
const EMA_ALPHA: f64 = 0.3;

/// 延迟感知重排的绝对滞后防抖阈值（毫秒）：靠后源需至少快出该值才允许提前。
const LATENCY_HYSTERESIS_MS: f64 = 50.0;

/// 延迟感知重排的相对滞后防抖比例：靠后源 EMA 需低于靠前源的该比例才允许提前。
const LATENCY_HYSTERESIS_RATIO: f64 = 0.75;

/// 单个 host 维度的健康与延迟状态。
#[derive(Debug, Clone, Default)]
struct HostHealth {
    consecutive_failures: u32,
    cooldown_until: Option<Instant>,
    ema_latency_ms: Option<f64>,
}

impl HostHealth {
    fn is_in_cooldown(&self, now: Instant) -> bool {
        self.cooldown_until.is_some_and(|until| now < until)
    }

    fn record_success(&mut self, latency: Duration) {
        self.consecutive_failures = 0;
        self.cooldown_until = None;
        let sample_ms = latency.as_secs_f64() * 1000.0;
        self.ema_latency_ms = Some(match self.ema_latency_ms {
            Some(prev) => EMA_ALPHA * sample_ms + (1.0 - EMA_ALPHA) * prev,
            None => sample_ms,
        });
    }

    fn record_failure(&mut self, is_rate_limited: bool, now: Instant) {
        self.consecutive_failures = self.consecutive_failures.saturating_add(1);
        let cooldown = if is_rate_limited {
            RATE_LIMIT_COOLDOWN
        } else if self.consecutive_failures < FAILURE_COOLDOWN_THRESHOLD {
            return;
        } else {
            let shift = (self.consecutive_failures - FAILURE_COOLDOWN_THRESHOLD).min(3);
            let factor = 1u32 << shift;
            BASE_FAILURE_COOLDOWN
                .saturating_mul(factor)
                .min(MAX_FAILURE_COOLDOWN)
        };
        let target_until = now + cooldown;
        self.cooldown_until = Some(match self.cooldown_until {
            Some(existing) if existing > target_until => existing,
            _ => target_until,
        });
    }
}

/// 线程外层加锁保护的镜像源健康追踪器（按 URL host 维度统计）。
#[derive(Debug, Default)]
pub(super) struct MirrorHealthTracker {
    hosts: HashMap<String, HostHealth>,
}

impl MirrorHealthTracker {
    /// 上报指定候选 URL 请求成功与耗时。
    pub(super) fn record_success(&mut self, candidate_url: &str, latency: Duration) {
        let Some(key) = extract_host_key(candidate_url) else {
            return;
        };
        self.hosts.entry(key).or_default().record_success(latency);
    }

    /// 上报指定候选 URL 请求失败（`is_rate_limited` 表示 HTTP 429）。
    pub(super) fn record_failure(
        &mut self,
        candidate_url: &str,
        is_rate_limited: bool,
        now: Instant,
    ) {
        let Some(key) = extract_host_key(candidate_url) else {
            return;
        };
        self.hosts
            .entry(key)
            .or_default()
            .record_failure(is_rate_limited, now);
    }

    /// 根据当前熔断冷却状态与 EMA 延迟对多候选 URL 列表重排。
    ///
    /// - 候选数量不超过 1 时原样返回；
    /// - 处于冷却期内的 host 降级排到末尾（不丢弃，保证兜底可用）；
    /// - 未冷却的候选源若均具备有效 EMA 样本，且靠后源满足滞后防抖条件显著更快，则将其排到前面。
    pub(super) fn rank_candidates(&self, candidates: Vec<String>, now: Instant) -> Vec<String> {
        if candidates.len() <= 1 || self.hosts.is_empty() {
            return candidates;
        }

        let mut healthy: Vec<(String, Option<f64>)> = Vec::with_capacity(candidates.len());
        let mut cooled: Vec<String> = Vec::new();

        for url in candidates {
            let state = extract_host_key(&url).and_then(|key| self.hosts.get(&key));
            if state.is_some_and(|h| h.is_in_cooldown(now)) {
                cooled.push(url);
            } else {
                let ema = state.and_then(|h| h.ema_latency_ms);
                healthy.push((url, ema));
            }
        }

        // 对未熔断的候选源应用带滞后防抖的 EMA 延迟感知排序（稳定插入排序）
        for i in 1..healthy.len() {
            let mut pos = i;
            while pos > 0 {
                let (Some(prev_ema), Some(curr_ema)) = (healthy[pos - 1].1, healthy[pos].1) else {
                    break;
                };
                if is_significantly_faster(curr_ema, prev_ema) {
                    healthy.swap(pos - 1, pos);
                    pos -= 1;
                } else {
                    break;
                }
            }
        }

        let mut ranked = Vec::with_capacity(healthy.len() + cooled.len());
        ranked.extend(healthy.into_iter().map(|(url, _)| url));
        ranked.extend(cooled);
        ranked
    }
}

/// 判断 `candidate_ms` 是否比 `baseline_ms` 显著更快（同时满足绝对与相对滞后防抖阈值）。
fn is_significantly_faster(candidate_ms: f64, baseline_ms: f64) -> bool {
    candidate_ms + LATENCY_HYSTERESIS_MS < baseline_ms
        && candidate_ms < baseline_ms * LATENCY_HYSTERESIS_RATIO
}

/// 提取 URL 的 host 维度追踪键（非默认端口时附带端口，便于本地多端口隔离测试）。
fn extract_host_key(url: &str) -> Option<String> {
    let parsed = Url::parse(url).ok()?;
    let host = parsed.host_str()?.to_ascii_lowercase();
    match parsed.port() {
        Some(port) => Some(format!("{host}:{port}")),
        None => Some(host),
    }
}

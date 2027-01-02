//! `stream_guard` 低速假死检测与 `Content-Range` 解析单元测试。

use std::time::{Duration, Instant};

use crate::net::stream_guard::{StallGuard, StallGuardConfig, parse_content_range_start};

#[test]
fn parse_content_range_valid_and_invalid_formats() {
    assert_eq!(parse_content_range_start("bytes 0-99/100"), Some(0));
    assert_eq!(
        parse_content_range_start("bytes 1024-2047/4096"),
        Some(1024)
    );
    assert_eq!(parse_content_range_start("bytes 512-1023/*"), Some(512));
    assert_eq!(parse_content_range_start("  bytes 10-20/30  "), Some(10));

    assert_eq!(parse_content_range_start("bytes */100"), None);
    assert_eq!(parse_content_range_start("bytes 20-10/30"), None);
    assert_eq!(parse_content_range_start("items 0-10/20"), None);
    assert_eq!(parse_content_range_start("bytes abc-10/20"), None);
    assert_eq!(parse_content_range_start(""), None);
}

#[test]
fn stall_guard_respects_grace_period_and_detects_slow_drip() {
    let cfg = StallGuardConfig {
        grace_period: Duration::from_secs(10),
        window: Duration::from_secs(5),
        min_bytes_per_sec: 1000,
    };
    let t0 = Instant::now();
    let mut guard = StallGuard::new_at(cfg, t0);

    // 宽限期内即使速率很低也不触发假死
    assert_eq!(
        guard.record_bytes_at(100, t0 + Duration::from_secs(5)),
        None
    );
    assert_eq!(
        guard.record_bytes_at(100, t0 + Duration::from_secs(9)),
        None
    );

    // 超过宽限期且满一个采样窗口，100 bytes / 5s = 20 B/s < 1000 B/s -> 触发假死
    let stalled = guard.check_at(t0 + Duration::from_secs(10));
    assert_eq!(stalled, Some(20));
}

#[test]
fn stall_guard_resets_window_when_healthy_and_disables_at_zero() {
    let cfg = StallGuardConfig {
        grace_period: Duration::from_secs(5),
        window: Duration::from_secs(5),
        min_bytes_per_sec: 1000,
    };
    let t0 = Instant::now();
    let mut guard = StallGuard::new_at(cfg, t0);

    // 首个窗口速率 2000 B/s >= 1000 B/s，健康并滚动窗口
    assert_eq!(
        guard.record_bytes_at(10_000, t0 + Duration::from_secs(5)),
        None
    );
    // 下一窗口未满 5 秒不触发
    assert_eq!(guard.check_at(t0 + Duration::from_secs(9)), None);
    // 下一窗口仅收到 500 字节（100 B/s），触发低速假死
    assert_eq!(
        guard.record_bytes_at(500, t0 + Duration::from_secs(10)),
        Some(100)
    );

    let disabled = StallGuard::new_at(
        StallGuardConfig {
            min_bytes_per_sec: 0,
            ..cfg
        },
        t0,
    );
    assert!(!disabled.is_enabled());
    assert!(disabled.next_check_deadline().is_none());
}

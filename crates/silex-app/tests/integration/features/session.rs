//! 会话与日志切片集成测试（日志环形缓冲区与脱敏导出）。

use silex_app::test_support::features::session::{LogFilter, LogRingBuffer, MAX_LOG_LINES};
use silex_core::launch::{GameLogEvent, GameLogLevel, LogSanitizer, LogStream};

#[test]
fn log_ring_buffer_caps_at_5000_lines_and_filters_accurately() {
    let mut ring = LogRingBuffer::with_capacity(MAX_LOG_LINES);
    for idx in 0..(MAX_LOG_LINES + 200) {
        let level = if idx % 10 == 0 {
            GameLogLevel::Error
        } else {
            GameLogLevel::Info
        };
        ring.push(GameLogEvent {
            stream: LogStream::Stdout,
            level,
            message: format!("line-{idx}"),
        });
    }

    assert_eq!(ring.capacity(), 5_000);
    assert_eq!(ring.len(), 5_000);
    assert_eq!(ring.dropped_count(), 200);

    let filter = LogFilter {
        level: Some(GameLogLevel::Error),
        keyword: "line-519".to_owned(),
        auto_scroll: true,
    };
    let matched = ring.filtered(&filter);
    assert_eq!(matched.len(), 1);
    assert_eq!(matched[0].message, "line-5190");

    let exported = ring.export_plain_text();
    assert!(exported.contains("[ERROR] line-5190\n"));
    assert!(!exported.contains("line-0\n"));
}

#[test]
fn log_ring_buffer_export_preserves_sanitized_redactions() {
    let mut sanitizer = LogSanitizer::new();
    sanitizer.register_secret("super-secret-token-xyz");
    let raw_line =
        "Auth --accessToken super-secret-token-xyz Bearer eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiIxIn0.sig";
    let clean_line = sanitizer.sanitize(raw_line);

    let mut ring = LogRingBuffer::with_capacity(16);
    ring.push(GameLogEvent {
        stream: LogStream::Stdout,
        level: GameLogLevel::Warn,
        message: clean_line,
    });

    let exported = ring.export_plain_text();
    assert!(!exported.contains("super-secret-token-xyz"));
    assert!(!exported.contains("eyJhbGciOiJIUzI1NiJ9"));
    assert!(exported.contains("[WARN]"));
    assert!(exported.contains("[REDACTED]"));
}

//! 日志环缓冲、下载进度聚合、账号错误本地化与设置表单纯函数单元测试。

use std::path::PathBuf;

use silex_core::launch::{GameLogEvent, GameLogLevel, LogStream};
use silex_core::minecraft::InstallEvent;
use silex_core::net::DownloadProgressEvent;
use tokio_util::sync::CancellationToken;

use crate::features::downloads::{DownloadTaskItem, DownloadTaskStage, DownloadTaskStatus};
use crate::features::session::logs_store::{LogFilter, LogRingBuffer, MAX_LOG_LINES};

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
    use silex_core::launch::LogSanitizer;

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

#[test]
fn download_task_aggregates_install_events_into_progress() {
    let mut task = DownloadTaskItem::new_running("task-1", "1.21.4", CancellationToken::new());

    task.apply_event(&InstallEvent::DownloadingFiles { total_files: 4 });
    assert_eq!(task.stage, DownloadTaskStage::DownloadingFiles);
    assert_eq!(task.remaining_files(), 4);

    task.apply_event(&InstallEvent::DownloadProgress(
        DownloadProgressEvent::Completed {
            destination: PathBuf::from("a.jar"),
            bytes: 1024,
            source_url: "https://example.invalid/a.jar".to_owned(),
        },
    ));
    task.apply_event(&InstallEvent::DownloadProgress(
        DownloadProgressEvent::Skipped {
            destination: PathBuf::from("b.jar"),
            bytes: 2048,
        },
    ));

    assert_eq!(task.completed_files, 2);
    assert_eq!(task.remaining_files(), 2);
    assert_eq!(task.downloaded_bytes, 3072);
    assert!((task.progress_ratio() - 0.5).abs() < f32::EPSILON);

    task.apply_event(&InstallEvent::Completed {
        total_files: 4,
        downloaded_files: 3,
        skipped_files: 1,
    });
    assert_eq!(task.status, DownloadTaskStatus::Completed);
    assert!((task.progress_ratio() - 1.0).abs() < f32::EPSILON);
}

#[test]
fn short_uuid_formatter_preserves_short_and_compacts_standard_uuids() {
    use crate::features::accounts::format_short_uuid;

    assert_eq!(
        format_short_uuid("8f3a1234-5678-90ab-cdef-12345678aa22"),
        "8f3a...aa22"
    );
    assert_eq!(format_short_uuid("short-id"), "short-id");
}

#[test]
fn localize_auth_error_maps_xsts_and_keyring_variants() {
    use silex_core::CoreError;
    use silex_core::auth::mc_authkit::{AuthError, XstsErrorCode};

    use crate::features::accounts::actions::localize_auth_error;

    rust_i18n::set_locale("zh-CN");
    let no_xbox = localize_auth_error(&CoreError::Auth(AuthError::Xsts(
        XstsErrorCode::NoXboxAccount,
    )));
    assert!(no_xbox.contains("Xbox"));

    let underage = localize_auth_error(&CoreError::Auth(AuthError::Xsts(
        XstsErrorCode::ChildAccountNeedsFamilyConsent,
    )));
    assert!(!underage.is_empty());

    let keyring = localize_auth_error(&CoreError::KeyringUnavailable {
        detail: "denied".to_owned(),
    });
    assert!(keyring.contains("凭据库"));
}

#[test]
fn parse_instance_config_form_validates_bounds_and_splits_jvm_args() -> Result<(), String> {
    use silex_core::config::InstanceIsolationOverride;

    use crate::features::instances::core::actions::parse_instance_config_form;

    let cfg = parse_instance_config_form(
        InstanceIsolationOverride::ForceIsolated,
        Some(PathBuf::from("C:\\Java\\bin\\java.exe")),
        "1024",
        "4096",
        "1280",
        "720",
        " -XX:+UseG1GC   -Dfile.encoding=UTF-8 ",
    )?;
    assert_eq!(cfg.isolation, InstanceIsolationOverride::ForceIsolated);
    assert_eq!(cfg.min_memory_mb, Some(1024));
    assert_eq!(cfg.max_memory_mb, Some(4096));
    assert_eq!(cfg.window_width, Some(1280));
    assert_eq!(cfg.window_height, Some(720));
    assert_eq!(
        cfg.custom_jvm_args,
        vec![
            "-XX:+UseG1GC".to_owned(),
            "-Dfile.encoding=UTF-8".to_owned()
        ]
    );

    let bad_range = parse_instance_config_form(
        InstanceIsolationOverride::Inherit,
        None,
        "4096",
        "1024",
        "",
        "",
        "",
    );
    assert!(bad_range.is_err());

    let bad_zero = parse_instance_config_form(
        InstanceIsolationOverride::Inherit,
        None,
        "0",
        "",
        "",
        "",
        "",
    );
    assert!(bad_zero.is_err());
    Ok(())
}

#[test]
fn format_speed_scales_bytes_kilobytes_and_megabytes() {
    use crate::features::downloads::actions::format_speed;

    assert_eq!(format_speed(512), "512 B/s");
    assert_eq!(format_speed(2048), "2 KB/s");
    assert_eq!(format_speed(5 * 1024 * 1024), "5.0 MB/s");
}

#[test]
fn settings_validators_clamp_concurrency_and_validate_mirror_urls() {
    use crate::features::settings::store::{
        MAX_CONCURRENCY, MIN_CONCURRENCY, clamp_concurrency, validate_mirror_base_url,
    };

    assert_eq!(clamp_concurrency(0), MIN_CONCURRENCY);
    assert_eq!(clamp_concurrency(32), 32);
    assert_eq!(clamp_concurrency(999), MAX_CONCURRENCY);

    assert_eq!(
        validate_mirror_base_url("  https://bmclapi2.bangbang93.com/  ")
            .ok()
            .as_deref(),
        Some("https://bmclapi2.bangbang93.com")
    );
    assert!(validate_mirror_base_url("ftp://example.com").is_err());
    assert!(validate_mirror_base_url("https://").is_err());
    assert!(validate_mirror_base_url("https://bad host.com").is_err());
}

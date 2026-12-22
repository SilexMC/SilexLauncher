//! `silex-app` 桌面应用层集中单元测试。

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use silex_core::launch::{GameLogEvent, GameLogLevel, LogStream};
use silex_core::minecraft::InstallEvent;
use silex_core::net::DownloadProgressEvent;
use tokio_util::sync::CancellationToken;

use crate::components::{MemorySegments, Tone};
use crate::config::{DEFAULT_MICROSOFT_CLIENT_ID, resolve_microsoft_client_id};
use crate::i18n::AppLocale;
use crate::runtime::{AbortOnDrop, TokioRuntime};
use crate::state::{
    DownloadTaskItem, DownloadTaskStage, DownloadTaskStatus, LogFilter, LogRingBuffer,
    MAX_LOG_LINES, throttled_channel,
};
use crate::theme::{AccentId, SilexTheme, SilexThemeMode, ThemeTokens};

#[test]
fn default_client_id_is_non_empty() {
    assert!(!DEFAULT_MICROSOFT_CLIENT_ID.is_empty());
    assert!(!resolve_microsoft_client_id().is_empty());
}

#[test]
fn locale_toggle_switches_between_zh_and_en() {
    assert_eq!(AppLocale::ZhCn.code(), "zh-CN");
    assert_eq!(AppLocale::EnUs.code(), "en-US");
    assert_eq!(AppLocale::ZhCn.toggled(), AppLocale::EnUs);
    assert_eq!(AppLocale::EnUs.toggled(), AppLocale::ZhCn);
}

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

#[test]
fn accent_presets_cover_all_eight_ids_with_safe_fallback() {
    let all = AccentId::all();
    assert_eq!(all.len(), 8);
    for accent in all {
        assert_eq!(AccentId::from_id(accent.id()), *accent);
        assert!(!accent.i18n_key().is_empty());
        let palette = accent.palette();
        assert_eq!(palette.id, *accent);
    }
    assert_eq!(AccentId::from_id("unknown-accent"), AccentId::Teal);
    assert_eq!(AccentId::from_id("  ROSE "), AccentId::Rose);
}

#[test]
fn theme_tokens_distinguish_dark_and_light_modes() {
    let dark = ThemeTokens::build(SilexThemeMode::Dark, AccentId::Teal.palette());
    let light = ThemeTokens::build(SilexThemeMode::Light, AccentId::Teal.palette());

    assert_ne!(dark.bg_window, light.bg_window);
    assert_ne!(dark.surface_card, light.surface_card);
    assert_ne!(dark.text_strong, light.text_strong);
    assert_eq!(dark.accent, light.accent);

    let theme = SilexTheme::new(SilexThemeMode::Dark, AccentId::Sky);
    assert!(theme.mode.is_dark());
    assert_eq!(theme.mode.toggled(), SilexThemeMode::Light);
    assert_eq!(theme.accent, AccentId::Sky);
    assert_eq!(theme.tokens.accent, AccentId::Sky.palette().main);
}

#[test]
fn throttled_channel_coalesces_burst_and_respects_max_batch() -> std::io::Result<()> {
    let rt = TokioRuntime::new()?;
    rt.handle.block_on(async {
        let (tx, mut rx) = throttled_channel::<u32>(256);
        for i in 0..120_u32 {
            assert!(tx.try_send(i));
        }
        drop(tx);

        let first = rx.recv_batch(Duration::from_millis(60), 100).await;
        assert_eq!(first.as_ref().map(Vec::len), Some(100));

        let second = rx.recv_batch(Duration::from_millis(60), 100).await;
        assert_eq!(second.as_ref().map(Vec::len), Some(20));

        let end = rx.recv_batch(Duration::from_millis(10), 100).await;
        assert!(end.is_none());
    });
    Ok(())
}

#[test]
fn throttled_channel_try_send_does_not_block_when_full() {
    let (tx, mut rx) = throttled_channel::<u32>(2);
    assert!(tx.try_send(1));
    assert!(tx.try_send(2));
    assert!(!tx.try_send(3));

    let drained = rx.try_drain_batch(10);
    assert_eq!(drained, vec![1, 2]);
}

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
fn download_task_aggregates_install_events_into_progress() {
    let mut task = DownloadTaskItem {
        id: "task-1".to_owned(),
        version: "1.21.4".to_owned(),
        stage: DownloadTaskStage::FetchingManifest,
        completed_files: 0,
        total_files: 0,
        downloaded_bytes: 0,
        status: DownloadTaskStatus::Running,
        error: None,
        cancel_token: CancellationToken::new(),
    };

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
fn memory_segments_clamp_ratios_within_unit_interval() {
    let normal = MemorySegments::from_mb(16_384, 6_144, 4_096);
    assert!((normal.system_ratio - 0.375).abs() < 0.001);
    assert!((normal.game_ratio - 0.25).abs() < 0.001);
    assert!((normal.free_ratio - 0.375).abs() < 0.001);

    let overflow = MemorySegments::from_mb(8_192, 6_144, 4_096);
    assert!((overflow.system_ratio + overflow.game_ratio - 1.0).abs() < 0.001);
    assert_eq!(overflow.free_ratio, 0.0);

    let zero_total = MemorySegments::from_mb(0, 1_024, 2_048);
    assert_eq!(zero_total.system_ratio, 0.0);
    assert_eq!(zero_total.game_ratio, 0.0);
    assert_eq!(zero_total.free_ratio, 1.0);
}

#[test]
fn status_tones_resolve_distinct_foreground_colors() {
    let tokens = ThemeTokens::build(SilexThemeMode::Dark, AccentId::Teal.palette());
    let (accent_fg, _) = Tone::Accent.colors(&tokens);
    let (success_fg, _) = Tone::Success.colors(&tokens);
    let (warning_fg, _) = Tone::Warning.colors(&tokens);
    let (danger_fg, _) = Tone::Danger.colors(&tokens);
    assert_eq!(accent_fg, tokens.accent);
    assert_eq!(success_fg, tokens.status_success);
    assert_eq!(warning_fg, tokens.status_warning);
    assert_eq!(danger_fg, tokens.status_danger);
}

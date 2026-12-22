//! `silex-app` 桌面应用层集中单元测试。

use std::collections::BTreeSet;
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

/// 解析 2 空格缩进的嵌套 YAML 语言包，提取全部叶子键路径（排除 `_version` 元键）。
fn parse_locale_leaf_keys(yaml: &str) -> (BTreeSet<String>, Vec<String>) {
    let mut keys = BTreeSet::new();
    let mut empty_values = Vec::new();
    let mut stack: Vec<(usize, String)> = Vec::new();

    for raw_line in yaml.lines() {
        let trimmed = raw_line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let indent = raw_line.len() - raw_line.trim_start_matches(' ').len();
        let Some((key_part, value_part)) = trimmed.split_once(':') else {
            continue;
        };
        let key = key_part.trim();
        if key == "_version" {
            continue;
        }
        let value = value_part.trim();

        while stack.last().is_some_and(|(level, _)| *level >= indent) {
            stack.pop();
        }

        if value.is_empty() {
            stack.push((indent, key.to_owned()));
        } else {
            let mut full_key = String::new();
            for (_, segment) in &stack {
                full_key.push_str(segment);
                full_key.push('.');
            }
            full_key.push_str(key);

            let unquoted = value.trim_matches('"').trim_matches('\'').trim();
            if unquoted.is_empty() {
                empty_values.push(full_key.clone());
            }
            assert!(
                keys.insert(full_key.clone()),
                "duplicate locale key detected: {full_key}"
            );
        }
    }

    (keys, empty_values)
}

#[test]
fn zh_cn_and_en_us_locales_have_identical_keys_and_non_empty_values() {
    let zh_yaml = include_str!("../../locales/zh-CN.yml");
    let en_yaml = include_str!("../../locales/en-US.yml");

    let (zh_keys, zh_empty) = parse_locale_leaf_keys(zh_yaml);
    let (en_keys, en_empty) = parse_locale_leaf_keys(en_yaml);

    assert!(zh_empty.is_empty(), "empty zh-CN values: {zh_empty:?}");
    assert!(en_empty.is_empty(), "empty en-US values: {en_empty:?}");
    assert!(!zh_keys.is_empty());

    let only_in_zh: Vec<&String> = zh_keys.difference(&en_keys).collect();
    let only_in_en: Vec<&String> = en_keys.difference(&zh_keys).collect();
    assert!(
        only_in_zh.is_empty() && only_in_en.is_empty(),
        "locale key mismatch: only_in_zh={only_in_zh:?}, only_in_en={only_in_en:?}"
    );

    for accent in AccentId::all() {
        assert!(
            zh_keys.contains(accent.i18n_key()),
            "missing accent i18n key: {}",
            accent.i18n_key()
        );
    }
}

#[test]
fn short_uuid_formatter_preserves_short_and_compacts_standard_uuids() {
    use crate::pages::accounts::format_short_uuid;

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

    use crate::state::accounts::actions::localize_auth_error;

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

    use crate::state::versions::actions::parse_instance_config_form;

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
fn scan_instance_contents_and_worlds_detects_disabled_suffix_and_saves() -> std::io::Result<()> {
    use crate::state::versions::InstanceContentFilter;
    use crate::state::versions::actions::{scan_instance_contents, scan_instance_worlds};

    let tmp = std::env::temp_dir().join(format!("silex-inst-scan-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(tmp.join("mods"))?;
    std::fs::create_dir_all(tmp.join("resourcepacks"))?;
    std::fs::create_dir_all(tmp.join("saves").join("MyWorld"))?;
    std::fs::write(tmp.join("mods").join("sodium.jar"), b"jar")?;
    std::fs::write(tmp.join("mods").join("iris.jar.disabled"), b"jar")?;
    std::fs::write(tmp.join("resourcepacks").join("faithful.zip"), b"zip")?;

    let contents = scan_instance_contents(&tmp);
    assert_eq!(contents.len(), 3);
    assert!(contents.iter().any(|c| {
        c.kind == InstanceContentFilter::Mod && c.display_name == "sodium.jar" && c.enabled
    }));
    assert!(contents.iter().any(|c| {
        c.kind == InstanceContentFilter::Mod && c.display_name == "iris.jar" && !c.enabled
    }));
    assert!(contents.iter().any(|c| {
        c.kind == InstanceContentFilter::ResourcePack && c.display_name == "faithful.zip"
    }));

    let worlds = scan_instance_worlds(&tmp);
    assert_eq!(worlds.len(), 1);
    assert_eq!(worlds[0].name, "MyWorld");

    let _ = std::fs::remove_dir_all(&tmp);
    Ok(())
}

#[test]
fn format_speed_scales_bytes_kilobytes_and_megabytes() {
    use crate::state::downloads::actions::format_speed;

    assert_eq!(format_speed(512), "512 B/s");
    assert_eq!(format_speed(2048), "2 KB/s");
    assert_eq!(format_speed(5 * 1024 * 1024), "5.0 MB/s");
}

#[test]
fn settings_validators_clamp_concurrency_and_validate_mirror_urls() {
    use crate::state::settings::{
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

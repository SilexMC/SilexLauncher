//! `silex-app` 桌面应用层集中单元测试入口。

mod app_helpers;
mod export_and_settings;
mod i18n;
mod modrinth_ui;
mod state_v02;
mod versions_tabs;

use i18n::parse_locale_leaf_keys;

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use crate::components::{MemorySegments, Tone};
use crate::config::{DEFAULT_MICROSOFT_CLIENT_ID, resolve_microsoft_client_id};
use crate::i18n::AppLocale;
use crate::runtime::throttle::throttled_channel;
use crate::runtime::{AbortOnDrop, TokioRuntime};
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

        let first = rx
            .recv_batch_with_timer(Duration::from_millis(60), 100, tokio::time::sleep)
            .await;
        assert_eq!(first.as_ref().map(Vec::len), Some(100));

        let second = rx
            .recv_batch_with_timer(Duration::from_millis(60), 100, tokio::time::sleep)
            .await;
        assert_eq!(second.as_ref().map(Vec::len), Some(20));

        let end = rx
            .recv_batch_with_timer(Duration::from_millis(10), 100, tokio::time::sleep)
            .await;
        assert!(end.is_none());
    });
    Ok(())
}

#[test]
fn throttled_channel_waits_for_timer_window_without_tokio_reactor() {
    // 模拟 GPUI 前台执行器：当前线程没有任何 Tokio Runtime / Reactor 上下文，
    // 发送端在收到首条事件后保持打开，验证不会触发 `there is no reactor running` panic。
    let (tx, mut rx) = throttled_channel::<u32>(16);
    assert!(tx.try_send(1));
    assert!(tx.try_send(2));

    let fut = rx.recv_batch_with_timer(Duration::from_millis(15), 10, |d| async move {
        std::thread::sleep(d);
    });
    let mut fut = std::pin::pin!(fut);
    let waker = std::task::Waker::noop();
    let mut cx = std::task::Context::from_waker(waker);

    let batch = match fut.as_mut().poll(&mut cx) {
        std::task::Poll::Ready(b) => b,
        std::task::Poll::Pending => panic!("inline sleep timer should resolve synchronously"),
    };
    assert_eq!(batch, Some(vec![1, 2]));
    drop(tx);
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

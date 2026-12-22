//! `silex-app` 桌面应用层集中单元测试。

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use crate::config::{DEFAULT_MICROSOFT_CLIENT_ID, resolve_microsoft_client_id};
use crate::i18n::AppLocale;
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

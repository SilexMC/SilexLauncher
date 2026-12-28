//! 主题模式、强调色板与配置映射往返测试。

use gpui_kit::WindowAppearance;
use silex_app::test_support::infra::AppLocale;
use silex_app::test_support::ui::{
    AccentId, SilexTheme, SilexThemeMode, ThemeTokens, WindowBackdropMode,
};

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
    assert_eq!(AccentId::from_id("unknown-accent"), AccentId::Sky);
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
fn locale_and_theme_config_mappings_roundtrip() {
    for locale in AppLocale::all() {
        assert_eq!(AppLocale::from_code(locale.code()), Some(*locale));
    }
    assert_eq!(AppLocale::from_code("zh_cn"), Some(AppLocale::ZhCn));
    assert_eq!(AppLocale::from_code("unknown"), None);

    for mode in [SilexThemeMode::Dark, SilexThemeMode::Light] {
        assert_eq!(SilexThemeMode::from_config(mode.to_config()), mode);
    }
    assert_eq!(
        SilexThemeMode::from_window_appearance(WindowAppearance::Dark),
        SilexThemeMode::Dark
    );
    assert_eq!(
        SilexThemeMode::from_window_appearance(WindowAppearance::VibrantLight),
        SilexThemeMode::Light
    );

    for accent in AccentId::all() {
        assert_eq!(AccentId::from_id(accent.id()), *accent);
    }
    for backdrop in WindowBackdropMode::all() {
        assert_eq!(
            WindowBackdropMode::from_config(backdrop.to_config()),
            *backdrop
        );
    }
}

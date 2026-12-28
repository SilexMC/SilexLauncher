//! 通用 UI 积木纯逻辑测试（内存条分段比例与状态色调解析）。

use silex_app::test_support::ui::{AccentId, MemorySegments, SilexThemeMode, ThemeTokens, Tone};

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

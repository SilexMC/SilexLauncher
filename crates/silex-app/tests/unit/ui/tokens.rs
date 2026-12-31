//! 自适应窗口尺寸计算的单元测试。

use super::LayoutTokens;

#[test]
fn large_display_keeps_preferred_main_window_size() {
    let resolved = LayoutTokens::resolve_window_size(
        (LayoutTokens::WINDOW_W, LayoutTokens::WINDOW_H),
        (LayoutTokens::WINDOW_MIN_W, LayoutTokens::WINDOW_MIN_H),
        Some((1920.0, 1040.0)),
    );

    assert_eq!(f32::from(resolved.initial.width), 960.0);
    assert_eq!(f32::from(resolved.initial.height), 640.0);
    assert_eq!(f32::from(resolved.min.width), 820.0);
    assert_eq!(f32::from(resolved.min.height), 540.0);
}

#[test]
fn fhd_125_percent_scales_down_proportionally_within_work_area() {
    // 1920x1080 @ 125% DPI 典型逻辑工作区（扣除任务栏）
    let resolved = LayoutTokens::resolve_window_size(
        (LayoutTokens::WINDOW_W, LayoutTokens::WINDOW_H),
        (LayoutTokens::WINDOW_MIN_W, LayoutTokens::WINDOW_MIN_H),
        Some((1536.0, 824.0)),
    );

    assert_eq!(f32::from(resolved.initial.width), 915.0);
    assert_eq!(f32::from(resolved.initial.height), 610.0);
    assert_eq!(f32::from(resolved.min.width), 820.0);
    assert_eq!(f32::from(resolved.min.height), 540.0);
}

#[test]
fn fhd_150_percent_clamps_to_compact_min_without_filling_screen() {
    // 1920x1080 @ 150% DPI 典型逻辑工作区（扣除任务栏）
    let resolved = LayoutTokens::resolve_window_size(
        (LayoutTokens::WINDOW_W, LayoutTokens::WINDOW_H),
        (LayoutTokens::WINDOW_MIN_W, LayoutTokens::WINDOW_MIN_H),
        Some((1280.0, 688.0)),
    );

    assert_eq!(f32::from(resolved.initial.width), 820.0);
    assert_eq!(f32::from(resolved.initial.height), 540.0);
    assert_eq!(f32::from(resolved.min.width), 820.0);
    assert_eq!(f32::from(resolved.min.height), 540.0);
}

#[test]
fn ultra_small_work_area_clamps_both_initial_and_min_size() {
    let resolved = LayoutTokens::resolve_window_size(
        (LayoutTokens::WINDOW_W, LayoutTokens::WINDOW_H),
        (LayoutTokens::WINDOW_MIN_W, LayoutTokens::WINDOW_MIN_H),
        Some((853.0, 448.0)),
    );

    assert_eq!(f32::from(resolved.min.width), 820.0);
    assert_eq!(f32::from(resolved.min.height), 424.0);
    assert_eq!(f32::from(resolved.initial.width), 820.0);
    assert_eq!(f32::from(resolved.initial.height), 424.0);
}

#[test]
fn missing_or_invalid_display_falls_back_to_preferred_and_min() {
    for area in [None, Some((0.0, 720.0)), Some((1280.0, -10.0))] {
        let resolved = LayoutTokens::resolve_window_size(
            (LayoutTokens::WINDOW_W, LayoutTokens::WINDOW_H),
            (LayoutTokens::WINDOW_MIN_W, LayoutTokens::WINDOW_MIN_H),
            area,
        );
        assert_eq!(f32::from(resolved.initial.width), LayoutTokens::WINDOW_W);
        assert_eq!(f32::from(resolved.initial.height), LayoutTokens::WINDOW_H);
        assert_eq!(f32::from(resolved.min.width), LayoutTokens::WINDOW_MIN_W);
        assert_eq!(f32::from(resolved.min.height), LayoutTokens::WINDOW_MIN_H);
    }
}

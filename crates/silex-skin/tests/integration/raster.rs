//! 软光栅化前景色、披风、背景层与直出 BGRA 一致性集成测试。

use silex_skin::{
    AnimPlayer, FrameBuffer, PlayerModel, RenderConfig, Renderer, SkinError, SkinVariant,
    SpotlightConfig,
};

use super::fixtures::{test_cape, test_skin};

#[test]
fn renders_voxel_skin_with_cape_and_animation() -> Result<(), SkinError> {
    let renderer = Renderer::new();
    let mut fb = FrameBuffer::new();
    let mut anim = AnimPlayer::default();
    let cape = test_cape()?;

    for (variant, skin) in [
        (SkinVariant::Classic, test_skin(false)?),
        (SkinVariant::Slim, test_skin(true)?),
    ] {
        let model = PlayerModel::build_for_texture(variant, &skin);
        let mut cfg = RenderConfig::new(160, 240);
        cfg.yaw_rad = 2.6;
        let pose = anim.advance(0.033);
        renderer.render_with_cape(&model, &skin, Some(&cape), &pose, &cfg, &mut fb)?;
        assert_eq!(fb.width(), 160);
        assert_eq!(fb.height(), 240);

        let opaque_count = fb
            .bgra_bytes()
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|px| px[3] == 255)
            .count();
        assert!(opaque_count > 3_500);
        assert_eq!(fb.bgra_bytes()[3], 0);
    }

    for _ in 0..300 {
        let _pose = anim.advance(0.033);
    }

    fb.shrink_and_clear();
    assert!(fb.bgra_bytes().is_empty());
    Ok(())
}

#[test]
fn pure_foreground_skips_backdrop_allocation_and_matches_direct_bgra_resolve()
-> Result<(), SkinError> {
    let renderer = Renderer::new();
    let skin = test_skin(false)?;
    let cape = test_cape()?;
    let model = PlayerModel::build_for_texture(SkinVariant::Classic, &skin);
    let mut anim = AnimPlayer::new(7);
    let pose = anim.advance(0.12);

    let mut fb_legacy = FrameBuffer::new();
    let mut fb_direct = FrameBuffer::new();
    let mut direct_out = Vec::new();

    for ssaa in [false, true] {
        for (ground_shadow, spotlight) in [
            (false, None),
            (true, None),
            (true, Some(SpotlightConfig::studio_dark())),
        ] {
            let mut cfg = RenderConfig::new(128, 176);
            cfg.ssaa = ssaa;
            cfg.yaw_rad = -0.45;
            cfg.ground_shadow = ground_shadow;
            cfg.spotlight = spotlight;

            renderer.render_with_cape(&model, &skin, Some(&cape), &pose, &cfg, &mut fb_legacy)?;
            renderer.render_with_cape_into_bgra(
                &model,
                &skin,
                Some(&cape),
                &pose,
                &cfg,
                &mut fb_direct,
                &mut direct_out,
            )?;

            let pure_fg = spotlight.is_none() && !ground_shadow;
            if pure_fg {
                assert_eq!(fb_legacy.backdrop_buffer_capacity(), 0);
                assert_eq!(fb_direct.backdrop_buffer_capacity(), 0);
            } else {
                assert!(fb_legacy.backdrop_buffer_capacity() >= 128 * 176 * 4);
                assert!(fb_direct.backdrop_buffer_capacity() >= 128 * 176 * 4);
            }

            assert_eq!(fb_direct.output_buffer_capacity(), 0);
            assert_eq!(direct_out.as_slice(), fb_legacy.bgra_bytes());

            let mut resolved_again = Vec::new();
            fb_direct.resolve_into_bgra(pure_fg, &mut resolved_again);
            assert_eq!(resolved_again.as_slice(), fb_legacy.bgra_bytes());
        }
    }

    // 验证从含背景切换回纯前景时，bg_premul 空间会被释放归零
    let mut pure_cfg = RenderConfig::new(128, 176);
    pure_cfg.ground_shadow = false;
    pure_cfg.spotlight = None;
    renderer.render_with_cape_into_bgra(
        &model,
        &skin,
        None,
        &pose,
        &pure_cfg,
        &mut fb_direct,
        &mut direct_out,
    )?;
    assert_eq!(fb_direct.backdrop_buffer_capacity(), 0);
    assert_eq!(fb_direct.output_buffer_capacity(), 0);

    // 验证 take_output_bgra 零拷贝移出内部输出缓冲
    let expected = fb_legacy.bgra_bytes().to_vec();
    let taken = fb_legacy.take_output_bgra();
    assert_eq!(taken, expected);
    assert!(fb_legacy.bgra_bytes().is_empty());

    Ok(())
}

#[test]
fn render_backdrop_into_bgra_matches_legacy_render_backdrop() -> Result<(), SkinError> {
    let renderer = Renderer::new();
    let mut cfg = RenderConfig::new(120, 160);
    cfg.ssaa = false;
    cfg.ground_shadow = true;
    cfg.spotlight = Some(SpotlightConfig::studio_light());

    let mut fb_legacy = FrameBuffer::new();
    renderer.render_backdrop(&cfg, &mut fb_legacy)?;

    let mut fb_direct = FrameBuffer::new();
    let mut direct_out = Vec::new();
    renderer.render_backdrop_into_bgra(&cfg, &mut fb_direct, &mut direct_out)?;

    assert_eq!(fb_direct.output_buffer_capacity(), 0);
    assert_eq!(direct_out.as_slice(), fb_legacy.bgra_bytes());
    Ok(())
}

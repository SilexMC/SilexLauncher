//! `silex-skin` 3D 皮肤软光栅化与离线快照集成测试。

use silex_skin::{
    AnimPlayer, BoneId, CapeTexture, FrameBuffer, IdleAnimation, PlayerModel, RenderConfig,
    Renderer, SkinError, SkinTexture, SkinVariant, SnapshotConfig, SpotlightConfig,
    render_skin_snapshot_webp,
};

fn test_skin(slim_accent: bool) -> Result<SkinTexture, SkinError> {
    let mut px = vec![0_u8; 64 * 64 * 4];
    let fill = |buf: &mut [u8], x0: u32, y0: u32, w: u32, h: u32, c: [u8; 4]| {
        for y in y0..y0 + h {
            for x in x0..x0 + w {
                let i = ((y * 64 + x) * 4) as usize;
                buf[i..i + 4].copy_from_slice(&c);
            }
        }
    };
    let skin = [184, 134, 102, 255];
    let shirt = if slim_accent {
        [92, 166, 98, 255]
    } else {
        [34, 148, 164, 255]
    };
    let pants = [58, 52, 138, 255];
    // 头部 / 躯干 / 手臂 / 腿部基础不透明色块
    fill(&mut px, 0, 0, 32, 16, skin);
    fill(&mut px, 16, 16, 24, 16, shirt);
    fill(&mut px, 40, 16, 16, 16, skin);
    fill(&mut px, 32, 48, 16, 16, skin);
    fill(&mut px, 0, 16, 16, 16, pants);
    fill(&mut px, 16, 48, 16, 16, pants);
    // 头部外层添加实色头发与半透明护目镜（验证 3D 外层体素化与 Pass 2 半透明分离）
    fill(&mut px, 32, 0, 32, 8, [70, 48, 30, 255]);
    fill(&mut px, 40, 8, 8, 2, [110, 220, 235, 160]);
    SkinTexture::from_rgba(64, 64, px)
}

fn test_cape() -> Result<CapeTexture, SkinError> {
    let mut px = vec![0_u8; 64 * 32 * 4];
    for y in 0..17 {
        for x in 0..22 {
            let i = ((y * 64 + x) * 4) as usize;
            px[i..i + 4].copy_from_slice(&[28, 168, 152, 255]);
        }
    }
    CapeTexture::from_rgba(64, 32, px)
}

#[test]
fn legacy_64x32_upgrades_to_standard_64x64() -> Result<(), SkinError> {
    let mut raw = vec![0_u8; 64 * 32 * 4];
    let idx = (20 * 64 + 4) * 4;
    raw[idx..idx + 4].copy_from_slice(&[220, 40, 30, 255]);

    let tex = SkinTexture::from_rgba(64, 32, raw)?;
    assert!(tex.is_standard_64x64());
    assert_eq!(tex.width(), 64);
    assert_eq!(tex.height(), 64);
    assert_eq!(tex.pixel(23, 52), [220, 40, 30, 255]);
    Ok(())
}

#[test]
fn hd_128x128_skin_falls_back_to_thin_shell() -> Result<(), SkinError> {
    let raw = vec![255_u8; 128 * 128 * 4];
    let tex = SkinTexture::from_rgba(128, 128, raw)?;
    assert!(!tex.is_standard_64x64());

    let model = PlayerModel::build_for_texture(SkinVariant::Classic, &tex);
    assert!(!model.uses_voxel_outer_layer());
    Ok(())
}

#[test]
fn standard_64x64_uses_voxel_outer_and_splits_translucent_pass() -> Result<(), SkinError> {
    let skin = test_skin(false)?;
    let model = PlayerModel::build_for_texture(SkinVariant::Classic, &skin);
    assert!(model.uses_voxel_outer_layer());

    let head = model.parts().iter().find(|p| p.bone == BoneId::Head);
    assert!(head.is_some());
    if let Some(head_part) = head {
        assert!(
            !head_part.translucent_tris.is_empty(),
            "translucent goggles on test skin should route to Pass 2"
        );
    }
    Ok(())
}

#[test]
fn invalid_dimensions_are_rejected() {
    let raw = vec![0_u8; 32 * 32 * 4];
    let res = SkinTexture::from_rgba(32, 32, raw);
    assert!(matches!(res, Err(SkinError::InvalidDimensions { .. })));
}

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
fn renders_lossless_webp_snapshot_with_expected_dimensions() -> Result<(), SkinError> {
    let skin = test_skin(false)?;
    let cfg = SnapshotConfig {
        width: 128,
        height: 176,
        ..SnapshotConfig::default()
    };
    let webp_bytes = render_skin_snapshot_webp(&skin, SkinVariant::Classic, None, &cfg)?;
    assert!(!webp_bytes.is_empty());
    assert_eq!(&webp_bytes[0..4], b"RIFF");
    assert_eq!(&webp_bytes[8..12], b"WEBP");

    let decoded = image::load_from_memory(&webp_bytes)?.into_rgba8();
    assert_eq!(decoded.dimensions(), (128, 176));
    let opaque_pixels = decoded.pixels().filter(|px| px[3] == 255).count();
    assert!(opaque_pixels > 2_000);
    Ok(())
}

#[test]
fn all_idle_animations_and_interact_produce_finite_poses() {
    let mut anim = AnimPlayer::new(42);
    for kind in IdleAnimation::ALL {
        anim.play_sub_idle(kind);
        assert_eq!(anim.active_sub_idle(), Some(kind));
        let steps = ((kind.duration() / 0.05).ceil() as usize) + 4;
        for _ in 0..steps {
            let pose = anim.advance(0.05);
            for bone in [
                BoneId::Head,
                BoneId::Body,
                BoneId::RightArm,
                BoneId::LeftArm,
                BoneId::RightLeg,
                BoneId::LeftLeg,
                BoneId::Cape,
            ] {
                assert!(pose.matrix_for(bone).is_finite());
            }
        }
        assert_eq!(anim.active_sub_idle(), None);
    }

    // 验证点击互动轻跳防连点鬼畜（播放中与冷却期内忽略重复触发）
    assert!(anim.trigger_interact());
    assert!(!anim.trigger_interact());
    for _ in 0..20 {
        let pose = anim.advance(0.04);
        assert!(pose.body.is_finite());
        assert!(pose.right_leg.is_finite());
        assert!(pose.cape.is_finite());
    }
    // 冷却结束后允许再次触发
    assert!(anim.trigger_interact());
}

#[test]
fn shuffle_bag_cycles_all_idle_animations_without_immediate_repeat() {
    let mut anim = AnimPlayer::new(2026);
    let mut seen = Vec::new();
    let mut prev: Option<IdleAnimation> = None;

    for _ in 0..2400 {
        let _ = anim.advance(0.05);
        let cur = anim.active_sub_idle();
        if cur != prev {
            if let Some(kind) = cur {
                if let Some(&last_seen) = seen.last() {
                    assert_ne!(
                        last_seen, kind,
                        "consecutive idle animations must not repeat"
                    );
                }
                seen.push(kind);
            }
            prev = cur;
        }
    }

    assert!(
        seen.len() >= IdleAnimation::ALL.len(),
        "expected full cycle of idle animations, got {}",
        seen.len()
    );
    for kind in IdleAnimation::ALL {
        assert!(
            seen.contains(&kind),
            "shuffle bag should play every idle animation ({kind:?})"
        );
    }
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

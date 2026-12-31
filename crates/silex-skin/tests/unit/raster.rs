//! 软光栅化前景色、披风、背景层与直出 BGRA 一致性单元测试。

use super::{ArmorOverlay, ArmorSlotRender, FrameBuffer, RenderConfig, Renderer, SpotlightConfig};
use crate::anim::AnimPlayer;
use crate::error::SkinError;
use crate::model::PlayerModel;
use crate::test_fixtures::{test_cape, test_skin};
use crate::texture::{ArmorTexture, SkinVariant};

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
        renderer.render_with_cape(
            &crate::SkinScene {
                model: &model,
                texture: &skin,
                cape: Some(&cape),
                armor: None,
                pose: &pose,
                config: &cfg,
            },
            &mut fb,
        )?;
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

            let scene = crate::SkinScene {
                model: &model,
                texture: &skin,
                cape: Some(&cape),
                armor: None,
                pose: &pose,
                config: &cfg,
            };
            renderer.render_with_cape(&scene, &mut fb_legacy)?;
            renderer.render_with_cape_into_bgra(&scene, &mut fb_direct, &mut direct_out)?;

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
        &crate::SkinScene {
            model: &model,
            texture: &skin,
            cape: None,
            armor: None,
            pose: &pose,
            config: &pure_cfg,
        },
        &mut fb_direct,
        &mut direct_out,
    )?;
    assert_eq!(fb_direct.backdrop_buffer_capacity(), 0);
    assert_eq!(fb_direct.output_buffer_capacity(), 0);

    Ok(())
}

fn solid_armor_texture(color: [u8; 4]) -> Result<ArmorTexture, SkinError> {
    let mut raw = vec![0_u8; 64 * 32 * 4];
    for px in raw.as_chunks_mut::<4>().0 {
        px.copy_from_slice(&color);
    }
    // 头盔正面中央留出透明开孔（测试 Alpha Cutout 不遮挡面部皮肤）
    for y in 10..14 {
        for x in 10..14 {
            let idx = (y * 64 + x) * 4;
            raw[idx..idx + 4].copy_from_slice(&[0, 0, 0, 0]);
        }
    }
    ArmorTexture::from_rgba(64, 32, raw)
}

#[test]
fn renders_armor_and_enchanted_glint_with_expected_pixel_diffs() -> Result<(), SkinError> {
    let renderer = Renderer::new();
    let skin = test_skin(false)?;
    let model = PlayerModel::build_for_texture(SkinVariant::Classic, &skin);
    let pose = crate::Pose::identity();
    let mut cfg = RenderConfig::new(128, 176);
    cfg.yaw_rad = -0.35;
    cfg.ground_shadow = false;
    cfg.spotlight = None;

    let layer1 = solid_armor_texture([64, 180, 210, 255])?;
    let layer2 = solid_armor_texture([48, 148, 184, 255])?;

    let mut fb = FrameBuffer::new();
    let mut base_bgra = Vec::new();
    renderer.render_with_cape_into_bgra(
        &crate::SkinScene {
            model: &model,
            texture: &skin,
            cape: None,
            armor: None,
            pose: &pose,
            config: &cfg,
        },
        &mut fb,
        &mut base_bgra,
    )?;

    let plain_overlay = ArmorOverlay {
        helmet: Some(ArmorSlotRender {
            texture: &layer1,
            enchanted: false,
        }),
        chestplate: Some(ArmorSlotRender {
            texture: &layer1,
            enchanted: false,
        }),
        leggings: Some(ArmorSlotRender {
            texture: &layer2,
            enchanted: false,
        }),
        boots: Some(ArmorSlotRender {
            texture: &layer1,
            enchanted: false,
        }),
        glint_phase: 0.0,
    };

    let mut armor_bgra = Vec::new();
    renderer.render_with_cape_into_bgra(
        &crate::SkinScene {
            model: &model,
            texture: &skin,
            cape: None,
            armor: Some(&plain_overlay),
            pose: &pose,
            config: &cfg,
        },
        &mut fb,
        &mut armor_bgra,
    )?;

    let diff_vs_bare = base_bgra
        .as_chunks::<4>()
        .0
        .iter()
        .zip(armor_bgra.as_chunks::<4>().0.iter())
        .filter(|(a, b)| a != b)
        .count();
    assert!(
        diff_vs_bare > 1_000,
        "equipped armor should visibly change rendered pixels (diff={diff_vs_bare})"
    );

    let enchanted_overlay_a = ArmorOverlay {
        helmet: Some(ArmorSlotRender {
            texture: &layer1,
            enchanted: true,
        }),
        chestplate: Some(ArmorSlotRender {
            texture: &layer1,
            enchanted: true,
        }),
        leggings: Some(ArmorSlotRender {
            texture: &layer2,
            enchanted: true,
        }),
        boots: Some(ArmorSlotRender {
            texture: &layer1,
            enchanted: true,
        }),
        glint_phase: 0.25,
    };
    let enchanted_overlay_b = ArmorOverlay {
        glint_phase: 2.1,
        ..enchanted_overlay_a
    };

    let mut glint_a_bgra = Vec::new();
    let mut glint_b_bgra = Vec::new();
    renderer.render_with_cape_into_bgra(
        &crate::SkinScene {
            model: &model,
            texture: &skin,
            cape: None,
            armor: Some(&enchanted_overlay_a),
            pose: &pose,
            config: &cfg,
        },
        &mut fb,
        &mut glint_a_bgra,
    )?;
    renderer.render_with_cape_into_bgra(
        &crate::SkinScene {
            model: &model,
            texture: &skin,
            cape: None,
            armor: Some(&enchanted_overlay_b),
            pose: &pose,
            config: &cfg,
        },
        &mut fb,
        &mut glint_b_bgra,
    )?;

    let diff_glint_vs_plain = armor_bgra
        .as_chunks::<4>()
        .0
        .iter()
        .zip(glint_a_bgra.as_chunks::<4>().0.iter())
        .filter(|(a, b)| a != b)
        .count();
    assert!(
        diff_glint_vs_plain > 1_000,
        "enchanted glint should visibly tint armor pixels (diff={diff_glint_vs_plain})"
    );

    let diff_phase = glint_a_bgra
        .as_chunks::<4>()
        .0
        .iter()
        .zip(glint_b_bgra.as_chunks::<4>().0.iter())
        .filter(|(a, b)| a != b)
        .count();
    assert!(
        diff_phase > 500,
        "advancing glint_phase should animate shimmer across armor (diff={diff_phase})"
    );

    Ok(())
}

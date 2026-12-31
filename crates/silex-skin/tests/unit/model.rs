//! 角色模型构建、体素化外层与 Pass 2 半透明分桶单元测试。

use super::{BoneId, PlayerModel};
use crate::error::SkinError;
use crate::model::types::PartMesh;
use crate::test_fixtures::test_skin;
use crate::texture::{ArmorSlot, SkinTexture, SkinVariant};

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

    assert_eq!(model.armor_parts(ArmorSlot::Helmet).len(), 1);
    assert_eq!(model.armor_parts(ArmorSlot::Chestplate).len(), 3);
    assert_eq!(model.armor_parts(ArmorSlot::Leggings).len(), 3);
    assert_eq!(model.armor_parts(ArmorSlot::Boots).len(), 2);
    for slot in ArmorSlot::ALL {
        for part in model.armor_parts(slot) {
            assert!(part.opaque_tris.iter().all(|tri| tri.is_overlay));
        }
    }
    Ok(())
}

#[test]
fn adjacent_armor_parts_have_clean_depth_hierarchy_without_squashing() -> Result<(), SkinError> {
    let skin = test_skin(false)?;

    let local_extent = |parts: &[PartMesh], bone: BoneId| -> (f32, f32) {
        let Some(part) = parts.iter().find(|p| p.bone == bone) else {
            return (f32::NAN, f32::NAN);
        };
        let min_x = part
            .opaque_tris
            .iter()
            .flat_map(|tri| tri.verts.iter())
            .map(|v| v.pos.x)
            .fold(f32::INFINITY, f32::min);
        let max_x = part
            .opaque_tris
            .iter()
            .flat_map(|tri| tri.verts.iter())
            .map(|v| v.pos.x)
            .fold(f32::NEG_INFINITY, f32::max);
        let max_z = part
            .opaque_tris
            .iter()
            .flat_map(|tri| tri.verts.iter())
            .map(|v| v.pos.z)
            .fold(f32::NEG_INFINITY, f32::max);
        (max_x - min_x, max_z)
    };

    for variant in [SkinVariant::Classic, SkinVariant::Slim] {
        let model = PlayerModel::build_for_texture(variant, &skin);

        let chest = model.armor_parts(ArmorSlot::Chestplate);
        let (_, body_z) = local_extent(chest, BoneId::Body);
        let (r_arm_w, r_arm_z) = local_extent(chest, BoneId::RightArm);
        let (l_arm_w, l_arm_z) = local_extent(chest, BoneId::LeftArm);
        // 护肩保持原版正方形截面（宽等于深）且明显高于胸甲躯干，防止待机摆动穿模
        assert!((r_arm_w - r_arm_z * 2.0).abs() < 1e-4);
        assert!((l_arm_w - l_arm_z * 2.0).abs() < 1e-4);
        assert!(r_arm_z - body_z >= 0.25 / 16.0);
        assert!(l_arm_z - body_z >= 0.25 / 16.0);

        let legs = model.armor_parts(ArmorSlot::Leggings);
        let (_, waist_z) = local_extent(legs, BoneId::Body);
        let (_, r_leg_z) = local_extent(legs, BoneId::RightLeg);
        let (_, l_leg_z) = local_extent(legs, BoneId::LeftLeg);
        // 胸甲躯干 > 护腿腰带 > 护腿双腿，且跨骨骼落差大于待机扭转位移
        assert!(body_z - waist_z >= 0.15 / 16.0);
        assert!(waist_z - r_leg_z >= 0.25 / 16.0);
        assert!(r_leg_z > l_leg_z);

        let boots = model.armor_parts(ArmorSlot::Boots);
        let (_, r_boot_z) = local_extent(boots, BoneId::RightLeg);
        let (_, l_boot_z) = local_extent(boots, BoneId::LeftLeg);
        assert!(r_boot_z > l_boot_z);
    }
    Ok(())
}

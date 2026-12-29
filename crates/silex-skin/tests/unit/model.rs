//! 角色模型构建、体素化外层与 Pass 2 半透明分桶单元测试。

use super::{BoneId, PlayerModel, SkinVariant};
use crate::error::SkinError;
use crate::test_fixtures::test_skin;
use crate::texture::SkinTexture;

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

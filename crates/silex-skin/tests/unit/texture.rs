//! 皮肤纹理校验与旧版格式升级单元测试。

use super::SkinTexture;
use crate::error::SkinError;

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
fn invalid_dimensions_are_rejected() {
    let raw = vec![0_u8; 32 * 32 * 4];
    let res = SkinTexture::from_rgba(32, 32, raw);
    assert!(matches!(res, Err(SkinError::InvalidDimensions { .. })));
}

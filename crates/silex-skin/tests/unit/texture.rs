//! 皮肤纹理校验、旧版格式升级与盔甲纹理合成单元测试。

use std::io::Cursor;

use image::{ImageFormat, Rgba, RgbaImage};

use super::{
    ArmorComposeInput, ArmorSlot, ArmorTexture, SkinTexture, SkinVariant, compose_armor_texture,
};
use crate::error::SkinError;

fn encode_png(img: &RgbaImage) -> Result<Vec<u8>, SkinError> {
    let mut buf = Cursor::new(Vec::new());
    img.write_to(&mut buf, ImageFormat::Png)?;
    Ok(buf.into_inner())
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
fn invalid_dimensions_are_rejected() {
    let raw = vec![0_u8; 32 * 32 * 4];
    let res = SkinTexture::from_rgba(32, 32, raw);
    assert!(matches!(res, Err(SkinError::InvalidDimensions { .. })));

    let bad_armor = ArmorTexture::from_rgba(64, 64, vec![0_u8; 64 * 64 * 4]);
    assert!(matches!(
        bad_armor,
        Err(SkinError::InvalidDimensions { .. })
    ));
}

#[test]
fn compose_armor_applies_leather_tint_overlay_and_trim_palette() -> Result<(), SkinError> {
    assert_eq!(ArmorSlot::ALL.len(), 4);

    // 1. 底图：64x32 白色不透明皮革底图（便于精确验证染色结果）
    let mut base = RgbaImage::from_pixel(64, 32, Rgba([0, 0, 0, 0]));
    for y in 0..16 {
        for x in 0..32 {
            base.put_pixel(x, y, Rgba([200, 200, 200, 255]));
        }
    }

    // 2. 不染色覆层：在 (2, 2) 放置不透明棕色搭扣，在 (3, 2) 放置半透明覆层
    let mut overlay = RgbaImage::from_pixel(64, 32, Rgba([0, 0, 0, 0]));
    overlay.put_pixel(2, 2, Rgba([120, 72, 40, 255]));
    overlay.put_pixel(3, 2, Rgba([255, 255, 255, 128]));

    // 3. 纹饰灰度遮罩：
    //    - (4, 2) 精确匹配调色板第 1 阶灰度 240
    //    - (5, 2) 近似匹配调色板第 2 阶灰度 120（输入 118）
    let mut trim_mask = RgbaImage::from_pixel(64, 32, Rgba([0, 0, 0, 0]));
    trim_mask.put_pixel(4, 2, Rgba([240, 240, 240, 255]));
    trim_mask.put_pixel(5, 2, Rgba([118, 118, 118, 255]));

    // 4. 基础灰度调色板与目标紫水晶调色板（8x1）
    let mut base_palette = RgbaImage::from_pixel(8, 1, Rgba([0, 0, 0, 0]));
    let mut mat_palette = RgbaImage::from_pixel(8, 1, Rgba([0, 0, 0, 0]));
    let grays = [240_u8, 120, 60, 30];
    let amethyst = [
        [232_u8, 178, 255],
        [168, 92, 224],
        [110, 48, 168],
        [64, 22, 108],
    ];
    for (i, (&g, &rgb)) in grays.iter().zip(amethyst.iter()).enumerate() {
        base_palette.put_pixel(i as u32, 0, Rgba([g, g, g, 255]));
        mat_palette.put_pixel(i as u32, 0, Rgba([rgb[0], rgb[1], rgb[2], 255]));
    }

    let base_png = encode_png(&base)?;
    let overlay_png = encode_png(&overlay)?;
    let trim_mask_png = encode_png(&trim_mask)?;
    let base_palette_png = encode_png(&base_palette)?;
    let mat_palette_png = encode_png(&mat_palette)?;

    let composed = compose_armor_texture(&ArmorComposeInput {
        base_png: &base_png,
        base_tint: Some([255, 128, 64]),
        overlay_png: Some(&overlay_png),
        trim_mask_png: Some(&trim_mask_png),
        trim_base_palette_png: Some(&base_palette_png),
        trim_material_palette_png: Some(&mat_palette_png),
    })?;

    assert_eq!(composed.width(), 64);
    assert_eq!(composed.height(), 32);

    // 未覆盖像素：200 * [255, 128, 64] / 255 ≈ [200, 100, 50]
    assert_eq!(composed.pixel(0, 0), [200, 100, 50, 255]);
    // 透明区域保持全透明
    assert_eq!(composed.pixel(50, 20), [0, 0, 0, 0]);
    // 不透明覆层不受 base_tint 影响
    assert_eq!(composed.pixel(2, 2), [120, 72, 40, 255]);
    // 半透明白色覆层与染色底图混合后整体提亮
    let blended = composed.pixel(3, 2);
    assert!(blended[0] > 200 && blended[1] > 150 && blended[2] > 120 && blended[3] == 255);
    // 纹饰精确匹配与容错匹配分别映射至紫水晶对应色阶
    assert_eq!(composed.pixel(4, 2), [232, 178, 255, 255]);
    assert_eq!(composed.pixel(5, 2), [168, 92, 224, 255]);
    // 最近邻采样与像素坐标一致
    assert_eq!(
        composed.sample_nearest(4.5 / 64.0, 2.5 / 32.0),
        [232, 178, 255, 255]
    );

    // 验证 PNG 直接解码路径
    let direct = ArmorTexture::from_png_bytes(&base_png)?;
    assert_eq!(direct.pixel(0, 0), [200, 200, 200, 255]);
    Ok(())
}

#[test]
fn compose_armor_skips_trim_mask_when_palette_missing() -> Result<(), SkinError> {
    let mut base = RgbaImage::from_pixel(64, 32, Rgba([0, 0, 0, 0]));
    base.put_pixel(4, 2, Rgba([40, 120, 200, 255]));

    let mut trim_mask = RgbaImage::from_pixel(64, 32, Rgba([0, 0, 0, 0]));
    trim_mask.put_pixel(4, 2, Rgba([240, 240, 240, 255]));

    let mut base_palette = RgbaImage::from_pixel(4, 1, Rgba([0, 0, 0, 0]));
    base_palette.put_pixel(0, 0, Rgba([240, 240, 240, 255]));

    let base_png = encode_png(&base)?;
    let trim_mask_png = encode_png(&trim_mask)?;
    let base_palette_png = encode_png(&base_palette)?;

    // 缺少材料调色板时跳过纹饰叠画，保留原底图像素而非叠加原始灰度遮罩
    let missing_mat = compose_armor_texture(&ArmorComposeInput {
        base_png: &base_png,
        base_tint: None,
        overlay_png: None,
        trim_mask_png: Some(&trim_mask_png),
        trim_base_palette_png: Some(&base_palette_png),
        trim_material_palette_png: None,
    })?;
    assert_eq!(missing_mat.pixel(4, 2), [40, 120, 200, 255]);

    // 缺少基础调色板时同样跳过纹饰叠画
    let missing_base = compose_armor_texture(&ArmorComposeInput {
        base_png: &base_png,
        base_tint: None,
        overlay_png: None,
        trim_mask_png: Some(&trim_mask_png),
        trim_base_palette_png: None,
        trim_material_palette_png: Some(&base_palette_png),
    })?;
    assert_eq!(missing_base.pixel(4, 2), [40, 120, 200, 255]);
    Ok(())
}

fn fill_rect(
    raw: &mut [u8],
    width: u32,
    xs: std::ops::Range<u32>,
    ys: std::ops::Range<u32>,
    rgba: [u8; 4],
) {
    for y in ys {
        for x in xs.clone() {
            let idx = ((y * width + x) * 4) as usize;
            raw[idx..idx + 4].copy_from_slice(&rgba);
        }
    }
}

#[test]
fn detect_variant_distinguishes_classic_slim_hd_and_legacy() -> Result<(), SkinError> {
    // 1. 64×64 Classic：手臂主体与 Classic 独占列均有不透明像素
    let mut classic_raw = vec![0_u8; 64 * 64 * 4];
    fill_rect(&mut classic_raw, 64, 44..47, 20..32, [210, 170, 140, 255]);
    fill_rect(&mut classic_raw, 64, 54..56, 20..32, [210, 170, 140, 255]);
    let classic = SkinTexture::from_rgba(64, 64, classic_raw)?;
    assert_eq!(classic.detect_variant(), SkinVariant::Classic);

    // 2. 64×64 Slim：手臂主体有像素，Classic 独占区全透明
    let mut slim_raw = vec![0_u8; 64 * 64 * 4];
    fill_rect(&mut slim_raw, 64, 44..47, 20..32, [210, 170, 140, 255]);
    fill_rect(&mut slim_raw, 64, 36..39, 52..64, [210, 170, 140, 255]);
    let slim = SkinTexture::from_rgba(64, 64, slim_raw)?;
    assert_eq!(slim.detect_variant(), SkinVariant::Slim);

    // 3. 128×128 高清 Slim：按 2× 比例缩放后仍准确识别 Slim；若在独占区写入 1 个像素则回落 Classic
    let mut hd_slim_raw = vec![0_u8; 128 * 128 * 4];
    fill_rect(&mut hd_slim_raw, 128, 88..94, 40..64, [180, 120, 90, 255]);
    let hd_slim = SkinTexture::from_rgba(128, 128, hd_slim_raw.clone())?;
    assert_eq!(hd_slim.detect_variant(), SkinVariant::Slim);

    fill_rect(&mut hd_slim_raw, 128, 84..85, 96..97, [180, 120, 90, 255]);
    let hd_classic = SkinTexture::from_rgba(128, 128, hd_slim_raw)?;
    assert_eq!(hd_classic.detect_variant(), SkinVariant::Classic);

    // 4. 64×32 旧版皮肤：即便右臂 Classic 独占列透明，仍强制返回 Classic
    let mut legacy_raw = vec![0_u8; 64 * 32 * 4];
    fill_rect(&mut legacy_raw, 64, 44..47, 20..32, [190, 150, 120, 255]);
    let legacy = SkinTexture::from_rgba(64, 32, legacy_raw)?;
    assert_eq!(legacy.detect_variant(), SkinVariant::Classic);

    // 5. 全透明空图不误判为 Slim
    let empty = SkinTexture::from_rgba(64, 64, vec![0_u8; 64 * 64 * 4])?;
    assert_eq!(empty.detect_variant(), SkinVariant::Classic);
    Ok(())
}

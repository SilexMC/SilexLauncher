//! Minecraft 3D 盔甲槽位、纹理与 CPU 合成器（皮革染色、覆层叠画与纹饰调色板替换）。

use image::RgbaImage;

use crate::error::SkinError;

/// 标准 Minecraft 盔甲纹理宽度（`64×32`）。
pub(crate) const STANDARD_ARMOR_WIDTH: u32 = 64;
/// 标准 Minecraft 盔甲纹理高度（`64×32`）。
pub(crate) const STANDARD_ARMOR_HEIGHT: u32 = 32;
/// Minecraft 原版未染色皮革盔甲默认颜色（`#A06540`）。
pub const DEFAULT_LEATHER_COLOR: [u8; 3] = [160, 101, 64];

/// 角色 4 个标准盔甲装备槽位。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ArmorSlot {
    /// 头盔（Layer 1，外扩 1px）。
    Helmet,
    /// 胸甲（Layer 1，外扩 1px）。
    Chestplate,
    /// 护腿（Layer 2，外扩 0.5px）。
    Leggings,
    /// 靴子（Layer 1，外扩 1px）。
    Boots,
}

impl ArmorSlot {
    /// 全部四个盔甲槽位的固定遍历顺序。
    pub const ALL: [Self; 4] = [Self::Helmet, Self::Chestplate, Self::Leggings, Self::Boots];

    /// 返回该槽位在 4 槽位固定数组中的索引。
    #[must_use]
    #[inline]
    pub(crate) const fn index(self) -> usize {
        self as usize
    }
}

/// 规范化后的 Minecraft 盔甲 RGBA 纹理（标准 `64×32` 或等比例高清 `2:1` 纹理）。
#[derive(Debug, Clone)]
pub struct ArmorTexture {
    width: u32,
    height: u32,
    pixels: Vec<u8>,
}

impl ArmorTexture {
    /// 从 PNG / 图像字节流解码盔甲纹理。
    pub fn from_png_bytes(bytes: &[u8]) -> Result<Self, SkinError> {
        let dynamic = image::load_from_memory(bytes)?;
        let rgba = dynamic.to_rgba8();
        let (width, height) = rgba.dimensions();
        Self::from_rgba(width, height, rgba.into_raw())
    }

    /// 从原始 RGBA 像素缓冲构造盔甲纹理（要求 `width == height * 2` 且 `width >= 64`）。
    pub fn from_rgba(width: u32, height: u32, rgba: Vec<u8>) -> Result<Self, SkinError> {
        let expected = (width as usize)
            .saturating_mul(height as usize)
            .saturating_mul(4);
        if width == 0 || height == 0 {
            return Err(SkinError::InvalidDimensions { width, height });
        }
        if rgba.len() != expected {
            return Err(SkinError::BufferLengthMismatch {
                expected,
                actual: rgba.len(),
            });
        }
        if width < STANDARD_ARMOR_WIDTH || height < STANDARD_ARMOR_HEIGHT || width != height * 2 {
            return Err(SkinError::InvalidDimensions { width, height });
        }
        Ok(Self {
            width,
            height,
            pixels: rgba,
        })
    }

    /// 纹理宽度（像素）。
    #[must_use]
    pub fn width(&self) -> u32 {
        self.width
    }

    /// 纹理高度（像素）。
    #[must_use]
    pub fn height(&self) -> u32 {
        self.height
    }

    /// 读取指定像素坐标的 RGBA 值（越界返回全透明 `[0, 0, 0, 0]`）。
    #[must_use]
    #[inline]
    pub fn pixel(&self, x: u32, y: u32) -> [u8; 4] {
        if x >= self.width || y >= self.height {
            return [0, 0, 0, 0];
        }
        let idx = ((y as usize) * (self.width as usize) + (x as usize)) * 4;
        if let Some(chunk) = self.pixels.get(idx..idx + 4) {
            [chunk[0], chunk[1], chunk[2], chunk[3]]
        } else {
            [0, 0, 0, 0]
        }
    }

    /// 像素风最近邻采样（`u`, `v` 均为 `[0.0, 1.0]` 归一化坐标，左上角为原点）。
    #[must_use]
    #[inline]
    pub fn sample_nearest(&self, u: f32, v: f32) -> [u8; 4] {
        let max_x = self.width.saturating_sub(1);
        let max_y = self.height.saturating_sub(1);
        let x = ((u.clamp(0.0, 0.999_999) * self.width as f32) as u32).min(max_x);
        let y = ((v.clamp(0.0, 0.999_999) * self.height as f32) as u32).min(max_y);
        self.pixel(x, y)
    }
}

/// 单件盔甲纹理 CPU 合成输入参数。
#[derive(Debug, Clone, Copy)]
pub struct ArmorComposeInput<'a> {
    /// 底图 PNG 字节流（如 `diamond.png` 或 `leather.png`）。
    pub base_png: &'a [u8],
    /// 可选皮革染色 RGB，对底图 RGB 做乘法染色（`c * tint / 255`）。
    pub base_tint: Option<[u8; 3]>,
    /// 可选不染色覆层 PNG 字节流（如 `leather_overlay.png`），按 Source-Over 叠画在底图之上。
    pub overlay_png: Option<&'a [u8]>,
    /// 可选纹饰灰度遮罩 PNG 字节流。
    pub trim_mask_png: Option<&'a [u8]>,
    /// 可选纹饰基础灰度索引调色板 PNG（如 `trim_palette.png`）。
    pub trim_base_palette_png: Option<&'a [u8]>,
    /// 可选目标纹饰材料调色板 PNG（如 `amethyst.png` 或 `diamond_darker.png`）。
    pub trim_material_palette_png: Option<&'a [u8]>,
}

/// 在 CPU 上按 Minecraft 原版管线合成最终盔甲纹理：
///
/// 1. 解码 `base_png` 并在提供 `base_tint` 时执行乘法染色；
/// 2. 若提供 `overlay_png`，按最近邻对齐尺寸后以 Source-Over 叠画在底图之上；
/// 3. 仅当同时提供 `trim_mask_png`、基础调色板与材料调色板（且映射表非空）时，
///    按调色板映射重着色并以 Source-Over 叠画到底图之上；任一调色板缺失时跳过纹饰叠画，
///    避免把原始灰度遮罩直接叠到盔甲上。
pub fn compose_armor_texture(input: &ArmorComposeInput<'_>) -> Result<ArmorTexture, SkinError> {
    let base_img = decode_rgba(input.base_png)?;
    let (width, height) = base_img.dimensions();
    if width < STANDARD_ARMOR_WIDTH || height < STANDARD_ARMOR_HEIGHT || width != height * 2 {
        return Err(SkinError::InvalidDimensions { width, height });
    }
    let mut pixels = base_img.into_raw();

    if let Some([tr, tg, tb]) = input.base_tint {
        for px in pixels.as_chunks_mut::<4>().0 {
            px[0] = mul_channel(px[0], tr);
            px[1] = mul_channel(px[1], tg);
            px[2] = mul_channel(px[2], tb);
        }
    }

    if let Some(overlay_bytes) = input.overlay_png {
        let overlay = decode_rgba(overlay_bytes)?;
        composite_nearest_over(&mut pixels, width, height, &overlay, |rgba| rgba);
    }

    if let (Some(trim_mask_bytes), Some(base_pal_bytes), Some(mat_pal_bytes)) = (
        input.trim_mask_png,
        input.trim_base_palette_png,
        input.trim_material_palette_png,
    ) {
        let trim_mask = decode_rgba(trim_mask_bytes)?;
        let base_pal = decode_rgba(base_pal_bytes)?;
        let mat_pal = decode_rgba(mat_pal_bytes)?;
        let palette_map = build_palette_map(&base_pal, &mat_pal);
        if !palette_map.is_empty() {
            composite_nearest_over(&mut pixels, width, height, &trim_mask, |rgba| {
                if rgba[3] == 0 {
                    return rgba;
                }
                if let Some([r, g, b]) =
                    lookup_palette_rgb(&palette_map, [rgba[0], rgba[1], rgba[2]])
                {
                    return [r, g, b, rgba[3]];
                }
                rgba
            });
        }
    }

    ArmorTexture::from_rgba(width, height, pixels)
}

/// 将灰度物品图标 PNG 按 `tint` 执行乘法染色，可选叠画不染色覆层后编码为 PNG 字节流。
///
/// 适用于皮革头盔/胸甲/护腿/靴子等原版拆分为「灰度底图 + 不染色覆层」的物品图标预合成。
pub fn compose_tinted_icon_png(
    base_png: &[u8],
    tint: [u8; 3],
    overlay_png: Option<&[u8]>,
) -> Result<Vec<u8>, SkinError> {
    let base_img = decode_rgba(base_png)?;
    let (width, height) = base_img.dimensions();
    if width == 0 || height == 0 {
        return Err(SkinError::InvalidDimensions { width, height });
    }
    let mut pixels = base_img.into_raw();
    let [tr, tg, tb] = tint;
    for px in pixels.as_chunks_mut::<4>().0 {
        px[0] = mul_channel(px[0], tr);
        px[1] = mul_channel(px[1], tg);
        px[2] = mul_channel(px[2], tb);
    }
    if let Some(overlay_bytes) = overlay_png {
        let overlay = decode_rgba(overlay_bytes)?;
        composite_nearest_over(&mut pixels, width, height, &overlay, |rgba| rgba);
    }
    let out = RgbaImage::from_raw(width, height, pixels)
        .ok_or(SkinError::InvalidDimensions { width, height })?;
    let out = upscale_nearest_rgba(out, 128);
    let mut encoded = Vec::new();
    let mut cursor = std::io::Cursor::new(&mut encoded);
    out.write_to(&mut cursor, image::ImageFormat::Png)?;
    Ok(encoded)
}

/// 将低分辨率像素风物品图标 PNG 按整数倍最近邻放大至至少 `min_size` 像素，避免 UI 双线性采样发糊。
///
/// 若原图已达到或超过 `min_size`，则直接返回原始字节的拷贝，不做有损重编码。
pub fn upscale_pixel_icon_png(png_bytes: &[u8], min_size: u32) -> Result<Vec<u8>, SkinError> {
    let img = decode_rgba(png_bytes)?;
    let (width, height) = img.dimensions();
    if width == 0 || height == 0 {
        return Err(SkinError::InvalidDimensions { width, height });
    }
    if width >= min_size && height >= min_size {
        return Ok(png_bytes.to_vec());
    }
    let out = upscale_nearest_rgba(img, min_size);
    let mut encoded = Vec::new();
    let mut cursor = std::io::Cursor::new(&mut encoded);
    out.write_to(&mut cursor, image::ImageFormat::Png)?;
    Ok(encoded)
}

/// 按最小整数倍率执行最近邻放大，保证像素风边缘绝对锐利且比例不变。
fn upscale_nearest_rgba(img: RgbaImage, min_size: u32) -> RgbaImage {
    let (width, height) = img.dimensions();
    let longest = width.max(height);
    if longest == 0 || longest >= min_size {
        return img;
    }
    let scale = min_size.div_ceil(longest).max(1);
    if scale <= 1 {
        return img;
    }
    image::imageops::resize(
        &img,
        width.saturating_mul(scale),
        height.saturating_mul(scale),
        image::imageops::FilterType::Nearest,
    )
}

/// 解码任意图像字节流为直通 RGBA8 图像。
fn decode_rgba(bytes: &[u8]) -> Result<RgbaImage, SkinError> {
    let dynamic = image::load_from_memory(bytes)?;
    Ok(dynamic.to_rgba8())
}

/// 单通道 8-bit 乘法染色（四舍五入）。
#[inline]
fn mul_channel(color: u8, tint: u8) -> u8 {
    ((u16::from(color) * u16::from(tint) + 127) / 255) as u8
}

/// 从基础调色板与目标材料调色板按像素扫描顺序提取非透明像素，构建 `base_rgb -> material_rgb` 映射表。
fn build_palette_map(base_pal: &RgbaImage, mat_pal: &RgbaImage) -> Vec<([u8; 3], [u8; 3])> {
    let base_colors = base_pal
        .pixels()
        .filter(|p| p.0[3] > 0)
        .map(|p| [p.0[0], p.0[1], p.0[2]]);
    let mat_colors = mat_pal
        .pixels()
        .filter(|p| p.0[3] > 0)
        .map(|p| [p.0[0], p.0[1], p.0[2]]);
    base_colors.zip(mat_colors).collect()
}

/// 在调色板映射表中查找精确 RGB 匹配；若无精确匹配则回退为 RGB 欧氏距离平方最近项。
fn lookup_palette_rgb(map: &[([u8; 3], [u8; 3])], key: [u8; 3]) -> Option<[u8; 3]> {
    let mut best: Option<(u32, [u8; 3])> = None;
    for &(src, dst) in map {
        if src == key {
            return Some(dst);
        }
        let dr = i32::from(src[0]) - i32::from(key[0]);
        let dg = i32::from(src[1]) - i32::from(key[1]);
        let db = i32::from(src[2]) - i32::from(key[2]);
        let dist_sq = (dr * dr + dg * dg + db * db) as u32;
        if best.is_none_or(|(best_dist, _)| dist_sq < best_dist) {
            best = Some((dist_sq, dst));
        }
    }
    best.map(|(_, rgb)| rgb)
}

/// 将 `src` 按最近邻对齐到 `(dst_w, dst_h)` 后，经 `transform` 变换像素并以直通 Source-Over 叠画到 `dst`。
fn composite_nearest_over<F>(dst: &mut [u8], dst_w: u32, dst_h: u32, src: &RgbaImage, transform: F)
where
    F: Fn([u8; 4]) -> [u8; 4],
{
    let (src_w, src_h) = src.dimensions();
    if src_w == 0 || src_h == 0 {
        return;
    }

    for y in 0..dst_h {
        let sy = ((u64::from(y) * u64::from(src_h)) / u64::from(dst_h)) as u32;
        for x in 0..dst_w {
            let sx = ((u64::from(x) * u64::from(src_w)) / u64::from(dst_w)) as u32;
            let raw = src.get_pixel(sx.min(src_w - 1), sy.min(src_h - 1)).0;
            let mapped = transform(raw);
            if mapped[3] == 0 {
                continue;
            }
            let idx = ((y as usize) * (dst_w as usize) + (x as usize)) * 4;
            if let Some(target) = dst.get_mut(idx..idx + 4) {
                blend_straight_over(target, mapped);
            }
        }
    }
}

/// 直通 RGBA Source-Over 像素混合。
#[inline]
fn blend_straight_over(dst: &mut [u8], src: [u8; 4]) {
    let sa = src[3];
    if sa == 255 || dst[3] == 0 {
        dst.copy_from_slice(&src);
        return;
    }
    let sa_f = f32::from(sa) * (1.0 / 255.0);
    let da_f = f32::from(dst[3]) * (1.0 / 255.0);
    let out_a = sa_f + da_f * (1.0 - sa_f);
    if out_a <= 1e-6 {
        dst.copy_from_slice(&[0, 0, 0, 0]);
        return;
    }
    let inv_out_a = 1.0 / out_a;
    let dst_weight = da_f * (1.0 - sa_f);
    for c in 0..3 {
        let blended = (f32::from(src[c]) * sa_f + f32::from(dst[c]) * dst_weight) * inv_out_a;
        dst[c] = blended.round().clamp(0.0, 255.0) as u8;
    }
    dst[3] = (out_a * 255.0).round().clamp(0.0, 255.0) as u8;
}

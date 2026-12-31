//! Minecraft 皮肤、披风与盔甲纹理加载、规范化与最近邻采样。

mod armor;

pub use armor::{
    ArmorComposeInput, ArmorSlot, ArmorTexture, DEFAULT_LEATHER_COLOR, compose_armor_texture,
    compose_tinted_icon_png, upscale_pixel_icon_png,
};
pub(crate) use armor::{STANDARD_ARMOR_HEIGHT, STANDARD_ARMOR_WIDTH};

use crate::error::SkinError;

/// 标准 Minecraft 皮肤纹理尺寸（64×64）。
pub(crate) const STANDARD_SKIN_SIZE: u32 = 64;
/// 标准 Minecraft 披风纹理宽度（64×32）。
pub(crate) const STANDARD_CAPE_WIDTH: u32 = 64;
/// 标准 Minecraft 披风纹理高度（64×32）。
pub(crate) const STANDARD_CAPE_HEIGHT: u32 = 32;

/// 玩家手臂模型变体。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SkinVariant {
    /// 经典宽臂模型（手臂宽 4 像素，如 Steve）。
    #[default]
    Classic,
    /// 纤细手臂模型（手臂宽 3 像素，如 Alex）。
    Slim,
}

/// 规范化后的 Minecraft 皮肤 RGBA 纹理。
///
/// - 标准 `64×64` 皮肤原样保存，`is_standard_64x64() == true`。
/// - 旧版 `64×32` 皮肤自动升级为 `64×64`（补齐左腿与左臂镜像区域），`is_standard_64x64() == true`。
/// - 高清正方形皮肤（如 `128×128`、`256×256`）原样保存，`is_standard_64x64() == false`（模型回退薄壳外层）。
#[derive(Debug, Clone)]
pub struct SkinTexture {
    width: u32,
    height: u32,
    pixels: Vec<u8>,
    is_legacy_64x32: bool,
}

impl SkinTexture {
    /// 从 PNG / 图像字节流解码并规范化皮肤纹理。
    pub fn from_image_bytes(bytes: &[u8]) -> Result<Self, SkinError> {
        let dynamic = image::load_from_memory(bytes)?;
        let rgba = dynamic.to_rgba8();
        let (width, height) = rgba.dimensions();
        Self::from_rgba(width, height, rgba.into_raw())
    }

    /// 从原始 RGBA 像素缓冲构造并规范化皮肤纹理。
    pub(crate) fn from_rgba(width: u32, height: u32, pixels: Vec<u8>) -> Result<Self, SkinError> {
        let expected = (width as usize)
            .saturating_mul(height as usize)
            .saturating_mul(4);
        if width == 0 || height == 0 {
            return Err(SkinError::InvalidDimensions { width, height });
        }
        if pixels.len() != expected {
            return Err(SkinError::BufferLengthMismatch {
                expected,
                actual: pixels.len(),
            });
        }

        // 旧版 64×32 皮肤升级为 64×64
        if width == STANDARD_SKIN_SIZE && height == 32 {
            return Ok(upgrade_legacy_64x32(&pixels));
        }

        // 合法皮肤尺寸：正方形且为 64 的正整数倍（64, 128, 256, 512...）
        let is_valid_square = width == height
            && width >= STANDARD_SKIN_SIZE
            && width.is_multiple_of(STANDARD_SKIN_SIZE);
        if !is_valid_square {
            return Err(SkinError::InvalidDimensions { width, height });
        }

        Ok(Self {
            width,
            height,
            pixels,
            is_legacy_64x32: false,
        })
    }

    /// 基于标准 Minecraft 皮肤手臂 UV 布局自动探测模型变体（Classic 4px 或 Slim 3px）。
    ///
    /// 规则：
    /// - 旧版 `64×32` 皮肤无 Slim 变体，直接返回 `SkinVariant::Classic`；
    /// - `64×64` 及高清等比皮肤：检查 Classic 4px 手臂独占 UV 区域
    ///   （右臂内层 `(54..56, 20..32)`、左臂内层 `(46..48, 52..64)`、
    ///   右臂顶底面 `(50..52, 16..20)`、左臂顶底面 `(42..44, 48..52)`，按 `width / 64` 缩放）。
    ///   若手臂有效主体区域存在非透明像素，且上述 Classic 独占区全部透明（`alpha == 0`），
    ///   则判定为 `SkinVariant::Slim`，否则返回 `SkinVariant::Classic`。
    #[must_use]
    pub fn detect_variant(&self) -> SkinVariant {
        if self.is_legacy_64x32 || self.height < self.width {
            return SkinVariant::Classic;
        }
        let scale = self.width / STANDARD_SKIN_SIZE;
        if scale == 0 {
            return SkinVariant::Classic;
        }

        // 先确认手臂有效主体区域存在非透明像素，避免全透明空图误判为 Slim
        let has_arm_body = self.region_has_visible_pixel(44, 47, 20, 32, scale)
            || self.region_has_visible_pixel(36, 39, 52, 64, scale);
        if !has_arm_body {
            return SkinVariant::Classic;
        }

        // 检查 Classic 4px 手臂独占 UV 区域是否存在任意非透明像素
        let has_classic_only_pixels = self.region_has_visible_pixel(54, 56, 20, 32, scale)
            || self.region_has_visible_pixel(46, 48, 52, 64, scale)
            || self.region_has_visible_pixel(50, 52, 16, 20, scale)
            || self.region_has_visible_pixel(42, 44, 48, 52, scale);

        if has_classic_only_pixels {
            SkinVariant::Classic
        } else {
            SkinVariant::Slim
        }
    }

    fn region_has_visible_pixel(&self, x0: u32, x1: u32, y0: u32, y1: u32, scale: u32) -> bool {
        for y in (y0 * scale)..(y1 * scale) {
            for x in (x0 * scale)..(x1 * scale) {
                if self.pixel(x, y)[3] > 0 {
                    return true;
                }
            }
        }
        false
    }

    /// 纹理宽度（像素）。
    #[must_use]
    pub fn width(&self) -> u32 {
        self.width
    }

    /// 纹理高度（像素）。
    #[must_use]
    pub(crate) fn height(&self) -> u32 {
        self.height
    }

    /// 是否为标准 `64×64` 纹理（决定是否启用 3D 外层立体体素化）。
    #[must_use]
    pub(crate) fn is_standard_64x64(&self) -> bool {
        self.width == STANDARD_SKIN_SIZE && self.height == STANDARD_SKIN_SIZE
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
    pub(crate) fn sample_nearest(&self, u: f32, v: f32) -> [u8; 4] {
        let max_x = self.width.saturating_sub(1);
        let max_y = self.height.saturating_sub(1);
        let x = ((u.clamp(0.0, 0.999_999) * self.width as f32) as u32).min(max_x);
        let y = ((v.clamp(0.0, 0.999_999) * self.height as f32) as u32).min(max_y);
        self.pixel(x, y)
    }
}

/// 规范化后的 Minecraft 披风 RGBA 纹理（标准 `64×32` 或等比例高清 `2:1` 纹理）。
#[derive(Debug, Clone)]
pub struct CapeTexture {
    width: u32,
    height: u32,
    pixels: Vec<u8>,
}

impl CapeTexture {
    /// 从 PNG / 图像字节流解码披风纹理。
    pub fn from_image_bytes(bytes: &[u8]) -> Result<Self, SkinError> {
        let dynamic = image::load_from_memory(bytes)?;
        let rgba = dynamic.to_rgba8();
        let (width, height) = rgba.dimensions();
        Self::from_rgba(width, height, rgba.into_raw())
    }

    /// 从原始 RGBA 像素缓冲构造披风纹理（要求 `width == height * 2` 且 `width >= 64`）。
    pub(crate) fn from_rgba(width: u32, height: u32, pixels: Vec<u8>) -> Result<Self, SkinError> {
        let expected = (width as usize)
            .saturating_mul(height as usize)
            .saturating_mul(4);
        if width == 0 || height == 0 {
            return Err(SkinError::InvalidDimensions { width, height });
        }
        if pixels.len() != expected {
            return Err(SkinError::BufferLengthMismatch {
                expected,
                actual: pixels.len(),
            });
        }
        if width < STANDARD_CAPE_WIDTH || height < STANDARD_CAPE_HEIGHT || width != height * 2 {
            return Err(SkinError::InvalidDimensions { width, height });
        }
        Ok(Self {
            width,
            height,
            pixels,
        })
    }

    /// 像素风最近邻采样（`u`, `v` 均为 `[0.0, 1.0]` 归一化坐标）。
    #[must_use]
    #[inline]
    pub(crate) fn sample_nearest(&self, u: f32, v: f32) -> [u8; 4] {
        let max_x = self.width.saturating_sub(1);
        let max_y = self.height.saturating_sub(1);
        let x = ((u.clamp(0.0, 0.999_999) * self.width as f32) as u32).min(max_x);
        let y = ((v.clamp(0.0, 0.999_999) * self.height as f32) as u32).min(max_y);
        let idx = ((y as usize) * (self.width as usize) + (x as usize)) * 4;
        if let Some(chunk) = self.pixels.get(idx..idx + 4) {
            [chunk[0], chunk[1], chunk[2], chunk[3]]
        } else {
            [0, 0, 0, 0]
        }
    }
}

/// 将旧版 `64×32` 皮肤规范化为 `64×64`：
/// 复制上半区，并按 Mojang 规范镜像拷贝右腿 → 左腿、右臂 → 左臂。
fn upgrade_legacy_64x32(src: &[u8]) -> SkinTexture {
    let mut dst = vec![0_u8; (STANDARD_SKIN_SIZE * STANDARD_SKIN_SIZE * 4) as usize];
    let top_bytes = (STANDARD_SKIN_SIZE * 32 * 4) as usize;
    if let (Some(dst_top), Some(src_top)) = (dst.get_mut(..top_bytes), src.get(..top_bytes)) {
        dst_top.copy_from_slice(src_top);
    }

    let copy_flip_x = |dst: &mut [u8], sx: u32, sy: u32, dx: u32, dy: u32, w: u32, h: u32| {
        for row in 0..h {
            for col in 0..w {
                let s_idx = (((sy + row) * 64 + (sx + (w - 1 - col))) * 4) as usize;
                let d_idx = (((dy + row) * 64 + (dx + col)) * 4) as usize;
                if let Some(px) = src.get(s_idx..s_idx + 4)
                    && let Some(target) = dst.get_mut(d_idx..d_idx + 4)
                {
                    target.copy_from_slice(px);
                }
            }
        }
    };

    // 右腿 (0, 16) -> 左腿 (16, 48)
    copy_flip_x(&mut dst, 4, 16, 20, 48, 4, 4);
    copy_flip_x(&mut dst, 8, 16, 24, 48, 4, 4);
    copy_flip_x(&mut dst, 0, 20, 24, 52, 4, 12);
    copy_flip_x(&mut dst, 4, 20, 20, 52, 4, 12);
    copy_flip_x(&mut dst, 8, 20, 16, 52, 4, 12);
    copy_flip_x(&mut dst, 12, 20, 28, 52, 4, 12);

    // 右臂 (40, 16) -> 左臂 (32, 48)
    copy_flip_x(&mut dst, 44, 16, 36, 48, 4, 4);
    copy_flip_x(&mut dst, 48, 16, 40, 48, 4, 4);
    copy_flip_x(&mut dst, 40, 20, 40, 52, 4, 12);
    copy_flip_x(&mut dst, 44, 20, 36, 52, 4, 12);
    copy_flip_x(&mut dst, 48, 20, 32, 52, 4, 12);
    copy_flip_x(&mut dst, 52, 20, 44, 52, 4, 12);

    SkinTexture {
        width: STANDARD_SKIN_SIZE,
        height: STANDARD_SKIN_SIZE,
        pixels: dst,
        is_legacy_64x32: true,
    }
}

#[cfg(test)]
#[path = "../tests/unit/texture.rs"]
mod tests;

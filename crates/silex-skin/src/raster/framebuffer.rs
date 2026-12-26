//! 可复用 CPU 帧缓冲与 2× SSAA BGRA 解析输出。

use crate::error::SkinError;

/// 可复用的 CPU 帧缓冲（零每帧堆分配）。
///
/// 内部保留超采样预乘 RGBA 缓冲、Z-Buffer 以及最终直通 BGRA 输出缓冲（直接对接 GPUI `RenderImage`）。
#[derive(Debug, Default)]
pub struct FrameBuffer {
    pub(super) out_w: u32,
    pub(super) out_h: u32,
    pub(super) render_w: u32,
    pub(super) render_h: u32,
    /// 预乘 Alpha RGBA 渲染缓冲（尺寸 `render_w * render_h * 4`）。
    pub(super) color_premul: Vec<u8>,
    /// 深度缓冲（尺寸 `render_w * render_h`）。
    pub(super) depth: Vec<f32>,
    /// 最终直通 BGRA 输出缓冲（尺寸 `out_w * out_h * 4`，直接供 GPUI `RenderImage` 使用）。
    pub(super) output_bgra: Vec<u8>,
}

impl FrameBuffer {
    /// 创建空帧缓冲（首次渲染时按需分配并跨帧复用）。
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// 确保内部缓冲与目标尺寸及 SSAA 开关匹配，并清空颜色与深度缓冲。
    pub(super) fn prepare(&mut self, out_w: u32, out_h: u32, ssaa: bool) -> Result<(), SkinError> {
        if out_w == 0 || out_h == 0 {
            return Err(SkinError::InvalidViewport {
                width: out_w,
                height: out_h,
            });
        }
        let scale = if ssaa { 2_u32 } else { 1_u32 };
        let render_w = out_w.saturating_mul(scale);
        let render_h = out_h.saturating_mul(scale);

        let render_pixels = (render_w as usize).saturating_mul(render_h as usize);
        let out_pixels = (out_w as usize).saturating_mul(out_h as usize);

        self.out_w = out_w;
        self.out_h = out_h;
        self.render_w = render_w;
        self.render_h = render_h;

        self.color_premul.resize(render_pixels * 4, 0);
        self.color_premul.fill(0);

        self.depth.resize(render_pixels, f32::INFINITY);
        self.depth.fill(f32::INFINITY);

        self.output_bgra.resize(out_pixels * 4, 0);
        Ok(())
    }

    pub(super) fn render_width(&self) -> u32 {
        self.render_w
    }

    pub(super) fn render_height(&self) -> u32 {
        self.render_h
    }

    /// 释放内部堆缓冲内存（切页离开衣柜时可主动调用以压低常驻内存）。
    pub fn shrink_and_clear(&mut self) {
        self.out_w = 0;
        self.out_h = 0;
        self.render_w = 0;
        self.render_h = 0;
        self.color_premul.clear();
        self.color_premul.shrink_to_fit();
        self.depth.clear();
        self.depth.shrink_to_fit();
        self.output_bgra.clear();
        self.output_bgra.shrink_to_fit();
    }

    /// 当前输出宽度（像素）。
    #[must_use]
    pub fn width(&self) -> u32 {
        self.out_w
    }

    /// 当前输出高度（像素）。
    #[must_use]
    pub fn height(&self) -> u32 {
        self.out_h
    }

    /// 获取直通 BGRA 输出字节切片（可直接封装为 GPUI `RenderImage`）。
    #[must_use]
    pub fn bgra_bytes(&self) -> &[u8] {
        &self.output_bgra
    }

    /// 拷贝转换为直通 RGBA 字节缓冲（适用于 PNG/WebP 编码与像素测试）。
    #[must_use]
    pub fn to_rgba_bytes(&self) -> Vec<u8> {
        let mut rgba = Vec::with_capacity(self.output_bgra.len());
        for px in self.output_bgra.as_chunks::<4>().0 {
            rgba.extend_from_slice(&[px[2], px[1], px[0], px[3]]);
        }
        rgba
    }
}

/// 将预乘 RGBA 内部缓冲解析（或 2×2 Box Downsample）为直通 BGRA 输出缓冲。
pub(super) fn resolve_to_bgra(fb: &mut FrameBuffer, ssaa: bool) {
    let out_w = fb.out_w as usize;
    let out_h = fb.out_h as usize;

    if !ssaa {
        for i in 0..(out_w * out_h) {
            let base = i * 4;
            if let (Some(src), Some(dst)) = (
                fb.color_premul.get(base..base + 4),
                fb.output_bgra.get_mut(base..base + 4),
            ) {
                let (r, g, b, a) = unpremultiply(src[0], src[1], src[2], src[3]);
                dst[0] = b;
                dst[1] = g;
                dst[2] = r;
                dst[3] = a;
            }
        }
        return;
    }

    let rw = fb.render_w as usize;
    for y in 0..out_h {
        let sy0 = y * 2;
        let sy1 = sy0 + 1;
        for x in 0..out_w {
            let sx0 = x * 2;
            let sx1 = sx0 + 1;

            let i00 = (sy0 * rw + sx0) * 4;
            let i10 = (sy0 * rw + sx1) * 4;
            let i01 = (sy1 * rw + sx0) * 4;
            let i11 = (sy1 * rw + sx1) * 4;

            let (Some(p00), Some(p10), Some(p01), Some(p11)) = (
                fb.color_premul.get(i00..i00 + 4),
                fb.color_premul.get(i10..i10 + 4),
                fb.color_premul.get(i01..i01 + 4),
                fb.color_premul.get(i11..i11 + 4),
            ) else {
                continue;
            };

            let avg = |c: usize| -> u8 {
                ((u16::from(p00[c])
                    + u16::from(p10[c])
                    + u16::from(p01[c])
                    + u16::from(p11[c])
                    + 2)
                    >> 2) as u8
            };

            let (r, g, b, a_out) = unpremultiply(avg(0), avg(1), avg(2), avg(3));
            let out_idx = (y * out_w + x) * 4;
            if let Some(dst) = fb.output_bgra.get_mut(out_idx..out_idx + 4) {
                dst[0] = b;
                dst[1] = g;
                dst[2] = r;
                dst[3] = a_out;
            }
        }
    }
}

#[inline]
fn unpremultiply(r_p: u8, g_p: u8, b_p: u8, a: u8) -> (u8, u8, u8, u8) {
    if a == 0 {
        (0, 0, 0, 0)
    } else if a == 255 {
        (r_p, g_p, b_p, 255)
    } else {
        let a_u16 = u16::from(a);
        let r = ((u16::from(r_p) * 255 + a_u16 / 2) / a_u16).min(255) as u8;
        let g = ((u16::from(g_p) * 255 + a_u16 / 2) / a_u16).min(255) as u8;
        let b = ((u16::from(b_p) * 255 + a_u16 / 2) / a_u16).min(255) as u8;
        (r, g, b, a)
    }
}

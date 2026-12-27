//! 可复用 CPU 帧缓冲与 4× RGSS MSAA / 1× BGRA 解析输出。

use crate::error::SkinError;

/// 可复用的 CPU 帧缓冲（零每帧堆分配）。
///
/// 内部保留 1× 背景层（聚光灯与脚底阴影）、角色预乘 RGBA 样本缓冲（1× 或 4× RGSS MSAA）、
/// Z-Buffer 以及最终直通 BGRA 输出缓冲（直接对接 GPUI `RenderImage`）。
#[derive(Debug, Default)]
pub struct FrameBuffer {
    pub(super) out_w: u32,
    pub(super) out_h: u32,
    pub(super) msaa_4x: bool,
    /// 1× 物理分辨率背景层（聚光灯 + 脚底阴影，预乘 Alpha RGBA，尺寸 `out_w * out_h * 4`）。
    pub(super) bg_premul: Vec<u8>,
    /// 角色预乘 Alpha RGBA 缓冲（1× 为 `out_w * out_h * 4`，4× MSAA 为 `out_w * out_h * 16`）。
    pub(super) color_premul: Vec<u8>,
    /// 深度缓冲（1× 为 `out_w * out_h`，4× MSAA 为 `out_w * out_h * 4`）。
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

    /// 确保内部缓冲与目标物理尺寸及抗锯齿开关（1× / 4× RGSS MSAA）匹配，并清空颜色与深度缓冲。
    pub(super) fn prepare(
        &mut self,
        out_w: u32,
        out_h: u32,
        msaa_4x: bool,
    ) -> Result<(), SkinError> {
        if out_w == 0 || out_h == 0 {
            return Err(SkinError::InvalidViewport {
                width: out_w,
                height: out_h,
            });
        }
        let samples = if msaa_4x { 4_usize } else { 1_usize };
        let out_pixels = (out_w as usize).saturating_mul(out_h as usize);
        let sample_count = out_pixels.saturating_mul(samples);

        self.out_w = out_w;
        self.out_h = out_h;
        self.msaa_4x = msaa_4x;

        self.bg_premul.resize(out_pixels * 4, 0);
        self.bg_premul.fill(0);

        self.color_premul.resize(sample_count * 4, 0);
        self.color_premul.fill(0);

        self.depth.resize(sample_count, f32::INFINITY);
        self.depth.fill(f32::INFINITY);

        self.output_bgra.resize(out_pixels * 4, 0);
        Ok(())
    }

    /// 释放内部堆缓冲内存（切页离开衣柜时可主动调用以压低常驻内存）。
    pub fn shrink_and_clear(&mut self) {
        self.out_w = 0;
        self.out_h = 0;
        self.msaa_4x = false;
        self.bg_premul.clear();
        self.bg_premul.shrink_to_fit();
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

/// 将角色样本缓冲（1× 或 4× RGSS MSAA）与 1× 背景层合成，并解析为直通 BGRA 输出缓冲。
pub(super) fn resolve_to_bgra(fb: &mut FrameBuffer, dilate_edges: bool) {
    if !fb.msaa_4x {
        for ((fg, bg), dst) in fb
            .color_premul
            .as_chunks::<4>()
            .0
            .iter()
            .zip(fb.bg_premul.as_chunks::<4>().0.iter())
            .zip(fb.output_bgra.as_chunks_mut::<4>().0.iter_mut())
        {
            write_composited_bgra(fg[0], fg[1], fg[2], fg[3], bg, dst);
        }
        if dilate_edges {
            dilate_transparent_edges(fb.out_w, fb.out_h, &mut fb.output_bgra);
        }
        return;
    }

    // 4× RGSS MSAA 解析：每个像素 4 个预乘子样本求均值，再与 1× 背景层做预乘 Src-Over 合成
    for ((samples, bg), dst) in fb
        .color_premul
        .as_chunks::<16>()
        .0
        .iter()
        .zip(fb.bg_premul.as_chunks::<4>().0.iter())
        .zip(fb.output_bgra.as_chunks_mut::<4>().0.iter_mut())
    {
        let fg_a = ((u16::from(samples[3])
            + u16::from(samples[7])
            + u16::from(samples[11])
            + u16::from(samples[15])
            + 2)
            >> 2) as u8;

        if fg_a == 0 {
            if bg[3] == 0 {
                dst[0] = 0;
                dst[1] = 0;
                dst[2] = 0;
                dst[3] = 0;
            } else {
                let (r, g, b, a) = unpremultiply(bg[0], bg[1], bg[2], bg[3]);
                dst[0] = b;
                dst[1] = g;
                dst[2] = r;
                dst[3] = a;
            }
            continue;
        }

        let fg_r = ((u16::from(samples[0])
            + u16::from(samples[4])
            + u16::from(samples[8])
            + u16::from(samples[12])
            + 2)
            >> 2) as u8;
        let fg_g = ((u16::from(samples[1])
            + u16::from(samples[5])
            + u16::from(samples[9])
            + u16::from(samples[13])
            + 2)
            >> 2) as u8;
        let fg_b = ((u16::from(samples[2])
            + u16::from(samples[6])
            + u16::from(samples[10])
            + u16::from(samples[14])
            + 2)
            >> 2) as u8;

        if fg_a == 255 {
            dst[0] = fg_b;
            dst[1] = fg_g;
            dst[2] = fg_r;
            dst[3] = 255;
            continue;
        }

        write_composited_bgra(fg_r, fg_g, fg_b, fg_a, bg, dst);
    }

    if dilate_edges {
        dilate_transparent_edges(fb.out_w, fb.out_h, &mut fb.output_bgra);
    }
}

/// 仅将 1× 背景层（聚光灯与脚底阴影）解析为直通 BGRA 输出缓冲。
pub(super) fn resolve_backdrop_only_to_bgra(fb: &mut FrameBuffer) {
    for (bg, dst) in fb
        .bg_premul
        .as_chunks::<4>()
        .0
        .iter()
        .zip(fb.output_bgra.as_chunks_mut::<4>().0.iter_mut())
    {
        if bg[3] == 0 {
            dst[0] = 0;
            dst[1] = 0;
            dst[2] = 0;
            dst[3] = 0;
        } else {
            let (r, g, b, a) = unpremultiply(bg[0], bg[1], bg[2], bg[3]);
            dst[0] = b;
            dst[1] = g;
            dst[2] = r;
            dst[3] = a;
        }
    }
}

/// 透明边缘颜色扩张（Color Bleed / Alpha Padding）：
///
/// 对所有 `alpha == 0` 且紧邻不透明/半透明角色像素的透明像素，复制相邻前景像素的 BGR 颜色
/// 并保持 `alpha == 0`。这样 GPU 在双线性采样直通 BGRA 纹理时，黑边与白边均不会出现任何
/// 伪白边或伪黑边（原地无分配，仅读取 `alpha > 0` 邻居，完全与遍历顺序无关）。
fn dilate_transparent_edges(width: u32, height: u32, bgra: &mut [u8]) {
    let w = width as usize;
    let h = height as usize;
    if w < 2 || h < 2 || bgra.len() < w * h * 4 {
        return;
    }

    const CARDINAL: [(isize, isize); 4] = [(-1, 0), (1, 0), (0, -1), (0, 1)];
    const DIAGONAL: [(isize, isize); 4] = [(-1, -1), (1, -1), (-1, 1), (1, 1)];

    for y in 0..h {
        for x in 0..w {
            let idx = (y * w + x) * 4;
            if bgra[idx + 3] != 0 {
                continue;
            }

            let mut best = [0_u8; 3];
            let mut best_a = 0_u8;

            for (dx, dy) in CARDINAL {
                let nx = x as isize + dx;
                let ny = y as isize + dy;
                if nx >= 0 && nx < w as isize && ny >= 0 && ny < h as isize {
                    let n_idx = (ny as usize * w + nx as usize) * 4;
                    let na = bgra[n_idx + 3];
                    if na > best_a {
                        best_a = na;
                        best = [bgra[n_idx], bgra[n_idx + 1], bgra[n_idx + 2]];
                    }
                }
            }

            if best_a == 0 {
                for (dx, dy) in DIAGONAL {
                    let nx = x as isize + dx;
                    let ny = y as isize + dy;
                    if nx >= 0 && nx < w as isize && ny >= 0 && ny < h as isize {
                        let n_idx = (ny as usize * w + nx as usize) * 4;
                        let na = bgra[n_idx + 3];
                        if na > best_a {
                            best_a = na;
                            best = [bgra[n_idx], bgra[n_idx + 1], bgra[n_idx + 2]];
                        }
                    }
                }
            }

            if best_a > 0 {
                bgra[idx] = best[0];
                bgra[idx + 1] = best[1];
                bgra[idx + 2] = best[2];
            }
        }
    }
}

/// 将预乘前景 `(fg_r, fg_g, fg_b, fg_a)` 与预乘背景 `bg` 做 Src-Over 合成并写入直通 BGRA。
#[inline]
fn write_composited_bgra(fg_r: u8, fg_g: u8, fg_b: u8, fg_a: u8, bg: &[u8], dst: &mut [u8]) {
    if fg_a == 255 {
        dst[0] = fg_b;
        dst[1] = fg_g;
        dst[2] = fg_r;
        dst[3] = 255;
        return;
    }

    if fg_a == 0 {
        if bg[3] == 0 {
            dst[0] = 0;
            dst[1] = 0;
            dst[2] = 0;
            dst[3] = 0;
        } else {
            let (r, g, b, a) = unpremultiply(bg[0], bg[1], bg[2], bg[3]);
            dst[0] = b;
            dst[1] = g;
            dst[2] = r;
            dst[3] = a;
        }
        return;
    }

    let (r_p, g_p, b_p, a_p) = if bg[3] == 0 {
        (fg_r, fg_g, fg_b, fg_a)
    } else {
        let inv_a = u16::from(255 - fg_a);
        let r = (u16::from(fg_r) + ((u16::from(bg[0]) * inv_a + 127) / 255)).min(255) as u8;
        let g = (u16::from(fg_g) + ((u16::from(bg[1]) * inv_a + 127) / 255)).min(255) as u8;
        let b = (u16::from(fg_b) + ((u16::from(bg[2]) * inv_a + 127) / 255)).min(255) as u8;
        let a = (u16::from(fg_a) + ((u16::from(bg[3]) * inv_a + 127) / 255)).min(255) as u8;
        (r, g, b, a)
    };

    let (r, g, b, a) = unpremultiply(r_p, g_p, b_p, a_p);
    dst[0] = b;
    dst[1] = g;
    dst[2] = r;
    dst[3] = a;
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

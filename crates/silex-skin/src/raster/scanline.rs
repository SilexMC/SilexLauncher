//! 逐像素扫描线热路径：1× 与 4× RGSS MSAA 覆盖率测试、透视 UV 采样与预乘混合。

use super::framebuffer::FrameBuffer;
use super::triangle::TriSetup;

/// 标准 4× 旋转网格（RGSS）子像素采样偏移（相对于像素中心 `(+0.5, +0.5)`）。
///
/// 4 个采样点在 X 与 Y 轴上均均匀分布于 `{0.125, 0.375, 0.625, 0.875}`，
/// 对近水平/近垂直方块轮廓边缘提供 4 级平滑过渡，同时保留像素贴图内部 100% 锐利度。
const RGSS4_OFFSETS: [(f32, f32); 4] = [
    (-0.125, -0.375),
    (0.375, -0.125),
    (-0.375, 0.125),
    (0.125, 0.375),
];

/// 1× 物理分辨率三角形扫描线光栅化。
pub(super) fn rasterize_1x<F: Fn(f32, f32) -> [u8; 4]>(
    s: &TriSetup,
    sample_tex: &F,
    fb: &mut FrameBuffer,
) {
    let stride = fb.out_w as usize;
    let min_x_usize = s.min_x as usize;
    let max_x_usize = s.max_x as usize;

    let mut w0_row = s.w0_init;
    let mut w1_row = s.w1_init;
    let mut w2_row = s.w2_init;

    for py in s.min_y..=s.max_y {
        let row_start = (py as usize) * stride;
        let Some(depth_row) = fb
            .depth
            .get_mut(row_start + min_x_usize..=row_start + max_x_usize)
        else {
            break;
        };
        let Some(color_row) = fb
            .color_premul
            .get_mut((row_start + min_x_usize) * 4..(row_start + max_x_usize + 1) * 4)
        else {
            break;
        };

        let mut w0 = w0_row;
        let mut w1 = w1_row;
        let mut w2 = w2_row;

        for (i, depth_slot) in depth_row.iter_mut().enumerate() {
            if w0 <= 0.0 && w1 <= 0.0 && w2 <= 0.0 {
                let b0 = w0 * s.inv_area;
                let b1 = w1 * s.inv_area;
                let b2 = w2 * s.inv_area;

                let z = b0 * s.sz0 + b1 * s.sz1 + b2 * s.sz2;
                if z < *depth_slot {
                    let inv_w = b0 * s.inv_w0 + b1 * s.inv_w1 + b2 * s.inv_w2;
                    if inv_w > 1e-6 {
                        let w_interp = 1.0 / inv_w;
                        let uv = (s.uv0 * b0 + s.uv1 * b1 + s.uv2 * b2) * w_interp;
                        let texel = sample_tex(uv.x, uv.y);

                        let c_off = i * 4;
                        if s.translucent_pass {
                            let alpha = texel[3];
                            if alpha != 0
                                && let Some(dst) = color_row.get_mut(c_off..c_off + 4)
                            {
                                blend_translucent_sample(texel, s.shade, dst);
                            }
                        } else if !s.is_overlay || texel[3] >= 128 {
                            *depth_slot = z;
                            if let Some(dst) = color_row.get_mut(c_off..c_off + 4) {
                                dst[0] = (f32::from(texel[0]) * s.shade).clamp(0.0, 255.0) as u8;
                                dst[1] = (f32::from(texel[1]) * s.shade).clamp(0.0, 255.0) as u8;
                                dst[2] = (f32::from(texel[2]) * s.shade).clamp(0.0, 255.0) as u8;
                                dst[3] = 255;
                            }
                        }
                    }
                }
            }

            w0 += s.dw0_dx;
            w1 += s.dw1_dx;
            w2 += s.dw2_dx;
        }

        w0_row += s.dw0_dy;
        w1_row += s.dw1_dy;
        w2_row += s.dw2_dy;
    }
}

/// 4× RGSS MSAA 三角形光栅化：
/// - 每个像素在 4 个旋转网格子像素点评估覆盖率与独立深度；
/// - 每个被覆盖的像素仅执行 **1 次** 质心透视 UV 贴图采样与光照计算（杜绝边界纹理溢出，
///   保留 Minecraft 像素贴图 100% 锐利度，同时大幅压低 CPU 算力开销）。
pub(super) fn rasterize_msaa4<F: Fn(f32, f32) -> [u8; 4]>(
    s: &TriSetup,
    sample_tex: &F,
    fb: &mut FrameBuffer,
) {
    let mut off_w0 = [0.0_f32; 4];
    let mut off_w1 = [0.0_f32; 4];
    let mut off_w2 = [0.0_f32; 4];
    for idx in 0..4 {
        let (ox, oy) = RGSS4_OFFSETS[idx];
        off_w0[idx] = ox * s.dw0_dx + oy * s.dw0_dy;
        off_w1[idx] = ox * s.dw1_dx + oy * s.dw1_dy;
        off_w2[idx] = ox * s.dw2_dx + oy * s.dw2_dy;
    }

    let stride = fb.out_w as usize;
    let min_x_usize = s.min_x as usize;
    let max_x_usize = s.max_x as usize;
    let span_pixels = max_x_usize - min_x_usize + 1;

    let mut w0_row = s.w0_init;
    let mut w1_row = s.w1_init;
    let mut w2_row = s.w2_init;

    for py in s.min_y..=s.max_y {
        let row_start = (py as usize) * stride + min_x_usize;
        let Some(depth_row) = fb
            .depth
            .get_mut(row_start * 4..(row_start + span_pixels) * 4)
        else {
            break;
        };
        let Some(color_row) = fb
            .color_premul
            .get_mut(row_start * 16..(row_start + span_pixels) * 16)
        else {
            break;
        };

        let mut w0 = w0_row;
        let mut w1 = w1_row;
        let mut w2 = w2_row;

        for (depth_px, color_px) in depth_row
            .as_chunks_mut::<4>()
            .0
            .iter_mut()
            .zip(color_row.as_chunks_mut::<16>().0.iter_mut())
        {
            // 1. 4 个旋转网格子像素覆盖率测试
            let mut mask = 0_u8;
            for k in 0..4 {
                if w0 + off_w0[k] <= 0.0 && w1 + off_w1[k] <= 0.0 && w2 + off_w2[k] <= 0.0 {
                    mask |= 1 << k;
                }
            }

            if mask != 0 {
                // 2. 质心/中心透视 UV 采样（全覆盖取像素中心，边缘像素取首个落点避免 UV 越界渗色）
                let (uw0, uw1, uw2) = if mask == 0b1111 {
                    (w0, w1, w2)
                } else {
                    let first = mask.trailing_zeros() as usize;
                    (w0 + off_w0[first], w1 + off_w1[first], w2 + off_w2[first])
                };

                let ub0 = uw0 * s.inv_area;
                let ub1 = uw1 * s.inv_area;
                let ub2 = uw2 * s.inv_area;
                let inv_w = ub0 * s.inv_w0 + ub1 * s.inv_w1 + ub2 * s.inv_w2;

                if inv_w > 1e-6 {
                    let w_interp = 1.0 / inv_w;
                    let uv = (s.uv0 * ub0 + s.uv1 * ub1 + s.uv2 * ub2) * w_interp;
                    let texel = sample_tex(uv.x, uv.y);

                    if s.translucent_pass {
                        if texel[3] != 0 {
                            for k in 0..4 {
                                if (mask & (1 << k)) == 0 {
                                    continue;
                                }
                                let z = ((w0 + off_w0[k]) * s.sz0
                                    + (w1 + off_w1[k]) * s.sz1
                                    + (w2 + off_w2[k]) * s.sz2)
                                    * s.inv_area;
                                if z < depth_px[k] {
                                    blend_translucent_sample(
                                        texel,
                                        s.shade,
                                        &mut color_px[k * 4..k * 4 + 4],
                                    );
                                }
                            }
                        }
                    } else if !s.is_overlay || texel[3] >= 128 {
                        let r_u8 = (f32::from(texel[0]) * s.shade).clamp(0.0, 255.0) as u8;
                        let g_u8 = (f32::from(texel[1]) * s.shade).clamp(0.0, 255.0) as u8;
                        let b_u8 = (f32::from(texel[2]) * s.shade).clamp(0.0, 255.0) as u8;

                        for k in 0..4 {
                            if (mask & (1 << k)) == 0 {
                                continue;
                            }
                            let z = ((w0 + off_w0[k]) * s.sz0
                                + (w1 + off_w1[k]) * s.sz1
                                + (w2 + off_w2[k]) * s.sz2)
                                * s.inv_area;
                            if z < depth_px[k] {
                                depth_px[k] = z;
                                let o = k * 4;
                                color_px[o] = r_u8;
                                color_px[o + 1] = g_u8;
                                color_px[o + 2] = b_u8;
                                color_px[o + 3] = 255;
                            }
                        }
                    }
                }
            }

            w0 += s.dw0_dx;
            w1 += s.dw1_dx;
            w2 += s.dw2_dx;
        }

        w0_row += s.dw0_dy;
        w1_row += s.dw1_dy;
        w2_row += s.dw2_dy;
    }
}

/// 对半透明子样本执行预乘 Source-Over 混合（不写 Z-Buffer）。
#[inline]
fn blend_translucent_sample(texel: [u8; 4], shade: f32, dst: &mut [u8]) {
    let alpha = texel[3];
    let r = (f32::from(texel[0]) * shade).clamp(0.0, 255.0);
    let g = (f32::from(texel[1]) * shade).clamp(0.0, 255.0);
    let b = (f32::from(texel[2]) * shade).clamp(0.0, 255.0);
    let src_a = f32::from(alpha) * (1.0 / 255.0);
    let inv_a = 1.0 - src_a;
    dst[0] = (r * src_a + f32::from(dst[0]) * inv_a).clamp(0.0, 255.0) as u8;
    dst[1] = (g * src_a + f32::from(dst[1]) * inv_a).clamp(0.0, 255.0) as u8;
    dst[2] = (b * src_a + f32::from(dst[2]) * inv_a).clamp(0.0, 255.0) as u8;
    dst[3] = (f32::from(alpha) + f32::from(dst[3]) * inv_a).clamp(0.0, 255.0) as u8;
}

//! 屏幕空间三角形光栅化（1× 与 4× RGSS MSAA）与双 Pass 混合。

use glam::{Mat4, Vec2, Vec3, Vec4};

use super::FrameBuffer;
use crate::model::Triangle;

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

/// 主方向光与背侧补光配置。
#[derive(Debug, Clone, Copy)]
pub(super) struct LightRig {
    key_light: Vec3,
    fill_light: Vec3,
}

impl Default for LightRig {
    fn default() -> Self {
        Self {
            key_light: Vec3::new(0.45, 0.78, 0.62).normalize(),
            fill_light: Vec3::new(-0.55, 0.25, -0.45).normalize(),
        }
    }
}

/// 在屏幕空间光栅化单个三角形（自动分发 1× 或 4× RGSS MSAA 管线）。
pub(super) fn rasterize_triangle<F: Fn(f32, f32) -> [u8; 4]>(
    tri: &Triangle,
    mvp: Mat4,
    world: Mat4,
    lights: LightRig,
    sample_tex: &F,
    translucent_pass: bool,
    fb: &mut FrameBuffer,
) {
    let rw = fb.out_w as f32;
    let rh = fb.out_h as f32;

    let mut clip = [Vec4::ZERO; 3];
    for i in 0..3 {
        let p = tri.verts[i].pos;
        let c = mvp * Vec4::new(p.x, p.y, p.z, 1.0);
        // 简单近平面剔除（角色始终位于相机前方约 4 单位，正常情况永不触发）
        if c.w <= 0.05 {
            return;
        }
        clip[i] = c;
    }

    let inv_w0 = 1.0 / clip[0].w;
    let inv_w1 = 1.0 / clip[1].w;
    let inv_w2 = 1.0 / clip[2].w;

    let sx0 = (clip[0].x * inv_w0 * 0.5 + 0.5) * rw;
    let sy0 = (0.5 - clip[0].y * inv_w0 * 0.5) * rh;
    let sz0 = clip[0].z * inv_w0;

    let sx1 = (clip[1].x * inv_w1 * 0.5 + 0.5) * rw;
    let sy1 = (0.5 - clip[1].y * inv_w1 * 0.5) * rh;
    let sz1 = clip[1].z * inv_w1;

    let sx2 = (clip[2].x * inv_w2 * 0.5 + 0.5) * rw;
    let sy2 = (0.5 - clip[2].y * inv_w2 * 0.5) * rh;
    let sz2 = clip[2].z * inv_w2;

    // 屏幕空间 Y 轴向下，CCW 朝外三角形的有符号面积为负；area >= 0 视为背面或退化三角形
    let area = edge_fn(sx0, sy0, sx1, sy1, sx2, sy2);
    if area >= -1e-5 {
        return;
    }
    let inv_area = 1.0 / area;

    // Flat Shading：每个面仅计算一次光照系数
    let world_n = world
        .transform_vector3(tri.verts[0].normal)
        .normalize_or_zero();
    let ndl_key = world_n.dot(lights.key_light).max(0.0);
    let ndl_fill = world_n.dot(lights.fill_light).max(0.0);
    let hemi_ambient = 0.58 + 0.06 * world_n.y;
    let shade = (hemi_ambient + 0.34 * ndl_key + 0.10 * ndl_fill).clamp(0.45, 1.06);

    // 计算屏幕空间整数包围盒
    let min_x = sx0.min(sx1).min(sx2).floor().max(0.0) as u32;
    let max_x = sx0.max(sx1).max(sx2).ceil().min(rw - 1.0) as u32;
    let min_y = sy0.min(sy1).min(sy2).floor().max(0.0) as u32;
    let max_y = sy0.max(sy1).max(sy2).ceil().min(rh - 1.0) as u32;
    if min_x > max_x || min_y > max_y {
        return;
    }

    let uv0 = tri.verts[0].uv * inv_w0;
    let uv1 = tri.verts[1].uv * inv_w1;
    let uv2 = tri.verts[2].uv * inv_w2;

    // 增量边缘函数步进参数（每像素仅做加法，大幅降低内层循环算力开销）
    let dw0_dx = sy1 - sy2;
    let dw1_dx = sy2 - sy0;
    let dw2_dx = sy0 - sy1;
    let dw0_dy = sx2 - sx1;
    let dw1_dy = sx0 - sx2;
    let dw2_dy = sx1 - sx0;

    let start_x = min_x as f32 + 0.5;
    let start_y = min_y as f32 + 0.5;
    let w0_init = edge_fn(sx1, sy1, sx2, sy2, start_x, start_y);
    let w1_init = edge_fn(sx2, sy2, sx0, sy0, start_x, start_y);
    let w2_init = edge_fn(sx0, sy0, sx1, sy1, start_x, start_y);

    let setup = TriSetup {
        inv_area,
        inv_w0,
        inv_w1,
        inv_w2,
        sz0,
        sz1,
        sz2,
        uv0,
        uv1,
        uv2,
        dw0_dx,
        dw1_dx,
        dw2_dx,
        dw0_dy,
        dw1_dy,
        dw2_dy,
        w0_init,
        w1_init,
        w2_init,
        min_x,
        max_x,
        min_y,
        max_y,
        shade,
        is_overlay: tri.is_overlay,
        translucent_pass,
    };

    if fb.msaa_4x {
        rasterize_msaa4(&setup, sample_tex, fb);
    } else {
        rasterize_1x(&setup, sample_tex, fb);
    }
}

struct TriSetup {
    inv_area: f32,
    inv_w0: f32,
    inv_w1: f32,
    inv_w2: f32,
    sz0: f32,
    sz1: f32,
    sz2: f32,
    uv0: Vec2,
    uv1: Vec2,
    uv2: Vec2,
    dw0_dx: f32,
    dw1_dx: f32,
    dw2_dx: f32,
    dw0_dy: f32,
    dw1_dy: f32,
    dw2_dy: f32,
    w0_init: f32,
    w1_init: f32,
    w2_init: f32,
    min_x: u32,
    max_x: u32,
    min_y: u32,
    max_y: u32,
    shade: f32,
    is_overlay: bool,
    translucent_pass: bool,
}

fn rasterize_1x<F: Fn(f32, f32) -> [u8; 4]>(s: &TriSetup, sample_tex: &F, fb: &mut FrameBuffer) {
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
fn rasterize_msaa4<F: Fn(f32, f32) -> [u8; 4]>(s: &TriSetup, sample_tex: &F, fb: &mut FrameBuffer) {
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

#[inline]
fn edge_fn(ax: f32, ay: f32, bx: f32, by: f32, px: f32, py: f32) -> f32 {
    (bx - ax) * (py - ay) - (by - ay) * (px - ax)
}

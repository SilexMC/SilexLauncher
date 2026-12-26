//! 屏幕空间三角形光栅化、双 Pass 混合与脚底接触阴影绘制。

use glam::{Mat4, Vec2, Vec3, Vec4};

use super::FrameBuffer;
use crate::model::Triangle;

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

/// 在屏幕空间光栅化单个三角形（背面剔除 + 透视校正 UV + 最近邻采样 + Z-Buffer / 双 Pass 混合）。
pub(super) fn rasterize_triangle<F: Fn(f32, f32) -> [u8; 4]>(
    tri: &Triangle,
    mvp: Mat4,
    world: Mat4,
    lights: LightRig,
    sample_tex: &F,
    translucent_pass: bool,
    fb: &mut FrameBuffer,
) {
    let rw = fb.render_w as f32;
    let rh = fb.render_h as f32;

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
    let mut w0_row = edge_fn(sx1, sy1, sx2, sy2, start_x, start_y);
    let mut w1_row = edge_fn(sx2, sy2, sx0, sy0, start_x, start_y);
    let mut w2_row = edge_fn(sx0, sy0, sx1, sy1, start_x, start_y);

    let stride = fb.render_w as usize;
    let is_overlay = tri.is_overlay;
    let min_x_usize = min_x as usize;
    let max_x_usize = max_x as usize;

    for py in min_y..=max_y {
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
            // area < 0，因此三角形内部满足 w0 <= 0 && w1 <= 0 && w2 <= 0
            if w0 <= 0.0 && w1 <= 0.0 && w2 <= 0.0 {
                let b0 = w0 * inv_area;
                let b1 = w1 * inv_area;
                let b2 = w2 * inv_area;

                let z = b0 * sz0 + b1 * sz1 + b2 * sz2;
                if z < *depth_slot {
                    let inv_w = b0 * inv_w0 + b1 * inv_w1 + b2 * inv_w2;
                    if inv_w > 1e-6 {
                        let w_interp = 1.0 / inv_w;
                        let uv = (uv0 * b0 + uv1 * b1 + uv2 * b2) * w_interp;
                        let texel = sample_tex(uv.x, uv.y);

                        let c_off = i * 4;
                        if translucent_pass {
                            let alpha = texel[3];
                            if alpha != 0
                                && let Some(dst) = color_row.get_mut(c_off..c_off + 4)
                            {
                                let r = (f32::from(texel[0]) * shade).clamp(0.0, 255.0);
                                let g = (f32::from(texel[1]) * shade).clamp(0.0, 255.0);
                                let b = (f32::from(texel[2]) * shade).clamp(0.0, 255.0);
                                let src_a = f32::from(alpha) * (1.0 / 255.0);
                                let inv_a = 1.0 - src_a;
                                dst[0] =
                                    (r * src_a + f32::from(dst[0]) * inv_a).clamp(0.0, 255.0) as u8;
                                dst[1] =
                                    (g * src_a + f32::from(dst[1]) * inv_a).clamp(0.0, 255.0) as u8;
                                dst[2] =
                                    (b * src_a + f32::from(dst[2]) * inv_a).clamp(0.0, 255.0) as u8;
                                dst[3] = (f32::from(alpha) + f32::from(dst[3]) * inv_a)
                                    .clamp(0.0, 255.0)
                                    as u8;
                            }
                        } else if !is_overlay || texel[3] >= 128 {
                            *depth_slot = z;
                            if let Some(dst) = color_row.get_mut(c_off..c_off + 4) {
                                dst[0] = (f32::from(texel[0]) * shade).clamp(0.0, 255.0) as u8;
                                dst[1] = (f32::from(texel[1]) * shade).clamp(0.0, 255.0) as u8;
                                dst[2] = (f32::from(texel[2]) * shade).clamp(0.0, 255.0) as u8;
                                dst[3] = 255;
                            }
                        }
                    }
                }
            }

            w0 += dw0_dx;
            w1 += dw1_dx;
            w2 += dw2_dx;
        }

        w0_row += dw0_dy;
        w1_row += dw1_dy;
        w2_row += dw2_dy;
    }
}

/// 绘制脚底柔和椭圆阴影（投影地板中心点到屏幕空间，零 Z-Write）。
pub(super) fn draw_ground_shadow(view_proj: Mat4, fb: &mut FrameBuffer) {
    let center = view_proj * Vec4::new(0.0, -1.0, 0.0, 1.0);
    let edge_x = view_proj * Vec4::new(0.56, -1.0, 0.0, 1.0);
    let edge_z = view_proj * Vec4::new(0.0, -1.0, 0.56, 1.0);
    if center.w <= 0.05 || edge_x.w <= 0.05 || edge_z.w <= 0.05 {
        return;
    }

    let rw = fb.render_w as f32;
    let rh = fb.render_h as f32;

    let to_screen = |c: Vec4| -> Vec2 {
        let inv = 1.0 / c.w;
        Vec2::new((c.x * inv * 0.5 + 0.5) * rw, (0.5 - c.y * inv * 0.5) * rh)
    };

    let c_s = to_screen(center);
    let rx = (to_screen(edge_x).x - c_s.x).abs().max(8.0);
    let ry = (to_screen(edge_z).y - c_s.y).abs().clamp(4.0, rx * 0.45);

    let min_x = (c_s.x - rx).floor().max(0.0) as u32;
    let max_x = (c_s.x + rx).ceil().min(rw - 1.0) as u32;
    let min_y = (c_s.y - ry).floor().max(0.0) as u32;
    let max_y = (c_s.y + ry).ceil().min(rh - 1.0) as u32;

    let stride = fb.render_w as usize;
    let inv_rx = 1.0 / rx;
    let inv_ry = 1.0 / ry;

    for py in min_y..=max_y {
        let dy = (py as f32 + 0.5 - c_s.y) * inv_ry;
        let dy2 = dy * dy;
        let row_offset = (py as usize) * stride;
        for px in min_x..=max_x {
            let dx = (px as f32 + 0.5 - c_s.x) * inv_rx;
            let d2 = dx * dx + dy2;
            if d2 >= 1.0 {
                continue;
            }
            let falloff = (1.0 - d2) * (1.0 - d2);
            let alpha = (falloff * 78.0).round().clamp(0.0, 255.0) as u8;
            let color_idx = (row_offset + px as usize) * 4;
            if let Some(dst) = fb.color_premul.get_mut(color_idx..color_idx + 4) {
                dst[0] = 0;
                dst[1] = 0;
                dst[2] = 0;
                dst[3] = alpha;
            }
        }
    }
}

#[inline]
fn edge_fn(ax: f32, ay: f32, bx: f32, by: f32, px: f32, py: f32) -> f32 {
    (bx - ax) * (py - ay) - (by - ay) * (px - ax)
}

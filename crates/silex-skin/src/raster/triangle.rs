//! 逐三角形阶段：近平面剔除、透视投影、背面剔除、Flat Shading 光照与增量边函数初始化。

use glam::{Mat4, Vec2, Vec3, Vec4};

use super::framebuffer::FrameBuffer;
use super::scanline::{rasterize_1x, rasterize_msaa4};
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

/// 逐三角形预处理结果（传递给逐像素扫描线热路径）。
pub(super) struct TriSetup {
    pub(super) inv_area: f32,
    pub(super) inv_w0: f32,
    pub(super) inv_w1: f32,
    pub(super) inv_w2: f32,
    pub(super) sz0: f32,
    pub(super) sz1: f32,
    pub(super) sz2: f32,
    pub(super) uv0: Vec2,
    pub(super) uv1: Vec2,
    pub(super) uv2: Vec2,
    pub(super) dw0_dx: f32,
    pub(super) dw1_dx: f32,
    pub(super) dw2_dx: f32,
    pub(super) dw0_dy: f32,
    pub(super) dw1_dy: f32,
    pub(super) dw2_dy: f32,
    pub(super) w0_init: f32,
    pub(super) w1_init: f32,
    pub(super) w2_init: f32,
    pub(super) min_x: u32,
    pub(super) max_x: u32,
    pub(super) min_y: u32,
    pub(super) max_y: u32,
    pub(super) shade: f32,
    pub(super) is_overlay: bool,
    pub(super) translucent_pass: bool,
}

/// 单个三角形光栅化 Pass 的矩阵、光照与混合模式参数。
#[derive(Debug, Clone, Copy)]
pub(super) struct TrianglePass {
    pub(super) mvp: Mat4,
    pub(super) world: Mat4,
    pub(super) lights: LightRig,
    pub(super) translucent_pass: bool,
}

/// 在屏幕空间光栅化单个三角形（自动分发 1× 或 4× RGSS MSAA 管线）。
pub(super) fn rasterize_triangle<F: Fn(f32, f32) -> [u8; 4]>(
    tri: &Triangle,
    pass: &TrianglePass,
    sample_tex: &F,
    fb: &mut FrameBuffer,
) {
    let Some(setup) = prepare_triangle(tri, pass, (fb.out_w as f32, fb.out_h as f32)) else {
        return;
    };

    if fb.msaa_4x {
        rasterize_msaa4(&setup, sample_tex, fb);
    } else {
        rasterize_1x(&setup, sample_tex, fb);
    }
}

/// 执行三角形近平面剔除、透视投影、背面剔除、Flat Shading 光照与包围盒/边函数初始化。
fn prepare_triangle(tri: &Triangle, pass: &TrianglePass, (rw, rh): (f32, f32)) -> Option<TriSetup> {
    let TrianglePass {
        mvp,
        world,
        lights,
        translucent_pass,
    } = *pass;
    let mut clip = [Vec4::ZERO; 3];
    for i in 0..3 {
        let p = tri.verts[i].pos;
        let c = mvp * Vec4::new(p.x, p.y, p.z, 1.0);
        // 简单近平面剔除（角色始终位于相机前方约 4 单位，正常情况永不触发）
        if c.w <= 0.05 {
            return None;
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
        return None;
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
        return None;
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

    Some(TriSetup {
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
    })
}

/// 二维有符号叉积边缘函数。
#[inline]
fn edge_fn(ax: f32, ay: f32, bx: f32, by: f32, px: f32, py: f32) -> f32 {
    (bx - ax) * (py - ay) - (by - ay) * (px - ax)
}

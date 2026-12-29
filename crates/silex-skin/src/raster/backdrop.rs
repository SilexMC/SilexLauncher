//! 1× 物理分辨率舞台聚光灯与脚底接触阴影软光栅绘制。
//!
//! 独立于角色 4× RGSS MSAA 缓冲绘制在 1× 背景层中，最终解析时与前景做预乘 Src-Over 合成，
//! 在保持平滑径向衰减的同时大幅降低 CPU 光栅化开销。

use glam::{Mat4, Vec2, Vec4};

use super::framebuffer::FrameBuffer;

/// 舞台聚光灯光晕与地面光斑配置（1× 物理分辨率纯像素级软光栅化，无硬边）。
#[derive(Debug, Clone, Copy)]
pub struct SpotlightConfig {
    /// 光源 RGB 颜色（0..=255）。
    pub color: [u8; 3],
    /// 角色背后柔和环境聚光峰值不透明度（0.0..=1.0）。
    pub halo_strength: f32,
    /// 脚底地面聚光光斑峰值不透明度（0.0..=1.0）。
    pub floor_strength: f32,
}

impl SpotlightConfig {
    /// 深色影棚聚光灯预设（冷白微光，突出中心主角轮廓与脚底光斑）。
    #[must_use]
    pub const fn studio_dark() -> Self {
        Self {
            color: [210, 228, 255],
            halo_strength: 0.13,
            floor_strength: 0.24,
        }
    }

    /// 浅色影棚柔光预设（极淡冷灰底盘柔影，在纯白背景上建立空间立足感）。
    #[must_use]
    pub const fn studio_light() -> Self {
        Self {
            color: [148, 163, 184],
            halo_strength: 0.05,
            floor_strength: 0.14,
        }
    }
}

/// 在 1× 背景层绘制平滑径向聚光光晕与脚底光斑（与 MSAA 角色解耦，大幅降低渲染耗时）。
pub(super) fn draw_stage_spotlight(
    view_proj: Mat4,
    spotlight: SpotlightConfig,
    fb: &mut FrameBuffer,
) {
    let rw = fb.out_w as f32;
    let rh = fb.out_h as f32;
    if rw < 2.0 || rh < 2.0 {
        return;
    }

    let r_col = f32::from(spotlight.color[0]);
    let g_col = f32::from(spotlight.color[1]);
    let b_col = f32::from(spotlight.color[2]);
    let stride = fb.out_w as usize;

    // 1. 角色背后柔和椭圆聚光光晕（以胸腔偏上为中心，三次方平滑衰减至 0，彻底避免边界截断）
    if spotlight.halo_strength > 0.001 {
        let cx = rw * 0.5;
        let cy = rh * 0.43;
        let rx = (rw * 0.44).max(16.0);
        let ry = (rh * 0.36).min(rh - cy - 16.0).max(16.0);
        let inv_rx = 1.0 / rx;
        let inv_ry = 1.0 / ry;
        let max_a = spotlight.halo_strength.clamp(0.0, 1.0);

        let min_x = (cx - rx).floor().max(0.0) as u32;
        let max_x = (cx + rx).ceil().min(rw - 1.0) as u32;
        let min_y = (cy - ry).floor().max(0.0) as u32;
        let max_y = (cy + ry).ceil().min(rh - 1.0) as u32;

        for py in min_y..=max_y {
            let dy = (py as f32 + 0.5 - cy) * inv_ry;
            let dy2 = dy * dy;
            if dy2 >= 1.0 {
                continue;
            }
            let row_offset = (py as usize) * stride;
            for px in min_x..=max_x {
                let dx = (px as f32 + 0.5 - cx) * inv_rx;
                let d2 = dx * dx + dy2;
                if d2 >= 1.0 {
                    continue;
                }
                let t = 1.0 - d2;
                let src_a = t * t * t * max_a;
                if src_a <= 0.001 {
                    continue;
                }
                let color_idx = (row_offset + px as usize) * 4;
                if let Some(dst) = fb.bg_premul.get_mut(color_idx..color_idx + 4) {
                    let inv_a = 1.0 - src_a;
                    dst[0] = (r_col * src_a + f32::from(dst[0]) * inv_a).clamp(0.0, 255.0) as u8;
                    dst[1] = (g_col * src_a + f32::from(dst[1]) * inv_a).clamp(0.0, 255.0) as u8;
                    dst[2] = (b_col * src_a + f32::from(dst[2]) * inv_a).clamp(0.0, 255.0) as u8;
                    dst[3] = (255.0 * src_a + f32::from(dst[3]) * inv_a).clamp(0.0, 255.0) as u8;
                }
            }
        }
    }

    // 2. 脚底地板聚光光斑（使用与脚底阴影完全一致的 3D 地板投影矩阵，贴合透视）
    if spotlight.floor_strength > 0.001 {
        let center = view_proj * Vec4::new(0.0, -1.0, 0.0, 1.0);
        let edge_x = view_proj * Vec4::new(1.18, -1.0, 0.0, 1.0);
        let edge_z = view_proj * Vec4::new(0.0, -1.0, 1.18, 1.0);
        if center.w > 0.05 && edge_x.w > 0.05 && edge_z.w > 0.05 {
            let to_screen = |c: Vec4| -> Vec2 {
                let inv = 1.0 / c.w;
                Vec2::new((c.x * inv * 0.5 + 0.5) * rw, (0.5 - c.y * inv * 0.5) * rh)
            };
            let c_s = to_screen(center);
            let max_ry_to_bottom = (rh - c_s.y - 8.0).max(6.0);
            let rx = (to_screen(edge_x).x - c_s.x).abs().clamp(16.0, rw * 0.46);
            let ry = (to_screen(edge_z).y - c_s.y)
                .abs()
                .clamp(6.0, (rx * 0.40).min(max_ry_to_bottom));
            let inv_rx = 1.0 / rx;
            let inv_ry = 1.0 / ry;
            let max_a = spotlight.floor_strength.clamp(0.0, 1.0);

            let min_x = (c_s.x - rx).floor().max(0.0) as u32;
            let max_x = (c_s.x + rx).ceil().min(rw - 1.0) as u32;
            let min_y = (c_s.y - ry).floor().max(0.0) as u32;
            let max_y = (c_s.y + ry).ceil().min(rh - 1.0) as u32;

            for py in min_y..=max_y {
                let dy = (py as f32 + 0.5 - c_s.y) * inv_ry;
                let dy2 = dy * dy;
                if dy2 >= 1.0 {
                    continue;
                }
                let row_offset = (py as usize) * stride;
                for px in min_x..=max_x {
                    let dx = (px as f32 + 0.5 - c_s.x) * inv_rx;
                    let d2 = dx * dx + dy2;
                    if d2 >= 1.0 {
                        continue;
                    }
                    let t = 1.0 - d2;
                    let src_a = t * t * max_a;
                    if src_a <= 0.001 {
                        continue;
                    }
                    let color_idx = (row_offset + px as usize) * 4;
                    if let Some(dst) = fb.bg_premul.get_mut(color_idx..color_idx + 4) {
                        let inv_a = 1.0 - src_a;
                        dst[0] =
                            (r_col * src_a + f32::from(dst[0]) * inv_a).clamp(0.0, 255.0) as u8;
                        dst[1] =
                            (g_col * src_a + f32::from(dst[1]) * inv_a).clamp(0.0, 255.0) as u8;
                        dst[2] =
                            (b_col * src_a + f32::from(dst[2]) * inv_a).clamp(0.0, 255.0) as u8;
                        dst[3] =
                            (255.0 * src_a + f32::from(dst[3]) * inv_a).clamp(0.0, 255.0) as u8;
                    }
                }
            }
        }
    }
}

/// 在 1× 背景层绘制脚底柔和椭圆阴影（与地面聚光灯自然叠合，最终于解析阶段置于角色之下）。
pub(super) fn draw_ground_shadow(view_proj: Mat4, fb: &mut FrameBuffer) {
    let center = view_proj * Vec4::new(0.0, -1.0, 0.0, 1.0);
    let edge_x = view_proj * Vec4::new(0.56, -1.0, 0.0, 1.0);
    let edge_z = view_proj * Vec4::new(0.0, -1.0, 0.56, 1.0);
    if center.w <= 0.05 || edge_x.w <= 0.05 || edge_z.w <= 0.05 {
        return;
    }

    let rw = fb.out_w as f32;
    let rh = fb.out_h as f32;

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

    let stride = fb.out_w as usize;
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
            let src_a = (falloff * (92.0 / 255.0)).clamp(0.0, 1.0);
            let inv_a = 1.0 - src_a;
            let color_idx = (row_offset + px as usize) * 4;
            if let Some(dst) = fb.bg_premul.get_mut(color_idx..color_idx + 4) {
                dst[0] = (f32::from(dst[0]) * inv_a).clamp(0.0, 255.0) as u8;
                dst[1] = (f32::from(dst[1]) * inv_a).clamp(0.0, 255.0) as u8;
                dst[2] = (f32::from(dst[2]) * inv_a).clamp(0.0, 255.0) as u8;
                dst[3] = (255.0 * src_a + f32::from(dst[3]) * inv_a).clamp(0.0, 255.0) as u8;
            }
        }
    }
}

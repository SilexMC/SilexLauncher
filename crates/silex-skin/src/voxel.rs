//! 64×64 标准皮肤 3D 外层立体体素化网格构建器（含邻接面剔除与不透明/半透明分桶）。
//!
//! 策略：
//! - 标准 `64×64` 皮肤：将 Hat / Jacket / Sleeves / Pants 六个外层区域的每个非透明像素挤出为带厚度的立体体素，
//!   跳过与相邻实心像素共享的内壁面，并将 `alpha == 255` 与 `1..=254` 分别归入不透明与半透明 Pass。
//! - 高清皮肤（`> 64×64`）：由 `model.rs` 自动回退至原版膨胀薄壳外层，避免生成数万微体素。

use glam::{Vec2, Vec3};

use crate::model::{Triangle, Vertex};
use crate::texture::{STANDARD_SKIN_SIZE, SkinTexture};

const TEX_SIZE: f32 = STANDARD_SKIN_SIZE as f32;

/// 单个外层区域的体素挤出定义。
#[derive(Debug, Clone, Copy)]
pub(crate) struct VoxelLayerSpec {
    /// 内层实体盒最小点（骨骼局部空间）。
    pub inner_min: Vec3,
    /// 内层实体盒最大点（骨骼局部空间）。
    pub inner_max: Vec3,
    /// 盒体像素尺寸 `(w, h, d)`。
    pub dims: (u32, u32, u32),
    /// 64×64 纹理上该外层展开图左上角原点 `(u0, v0)`。
    pub uv_origin: (u32, u32),
    /// 体素向外挤出厚度（世界单位，例如头部 `0.5 / 16.0`，躯干四肢 `0.25 / 16.0`）。
    pub thickness: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum BoxFace {
    Front,  // +Z
    Back,   // -Z
    Right,  // -X (viewer's left)
    Left,   // +X (viewer's right)
    Top,    // +Y
    Bottom, // -Y
}

impl BoxFace {
    const ALL: [Self; 6] = [
        Self::Front,
        Self::Back,
        Self::Right,
        Self::Left,
        Self::Top,
        Self::Bottom,
    ];
}

/// 为标准 `64×64` 皮肤的指定外层区域构建 3D 立体体素网格，并按 Alpha 自动分桶。
pub(crate) fn append_voxel_outer_layer(
    spec: &VoxelLayerSpec,
    texture: &SkinTexture,
    opaque_out: &mut Vec<Triangle>,
    translucent_out: &mut Vec<Triangle>,
) {
    let (w, h, d) = spec.dims;
    let (u0, v0) = spec.uv_origin;
    let size = spec.inner_max - spec.inner_min;
    let step_x = size.x / w as f32;
    let step_y = size.y / h as f32;
    let step_z = size.z / d as f32;
    let t = spec.thickness;

    for face in BoxFace::ALL {
        let (fu, fv, fw, fh) = face_tex_rect(face, u0, v0, w, h, d);

        for row in 0..fh {
            for col in 0..fw {
                let tx = fu + col;
                let ty = fv + row;
                let alpha = texture.pixel(tx, ty)[3];
                if alpha == 0 {
                    continue;
                }

                let is_opaque = alpha == 255;
                let dst = if is_opaque {
                    &mut *opaque_out
                } else {
                    &mut *translucent_out
                };

                // 检查同面上 4 个相邻像素（用于剔除共享内壁）
                let neighbor_occludes = |nc: i32, nr: i32| -> bool {
                    if nc < 0 || nr < 0 || nc >= fw as i32 || nr >= fh as i32 {
                        return false;
                    }
                    let na = texture.pixel(fu + nc as u32, fv + nr as u32)[3];
                    if is_opaque {
                        na == 255
                    } else {
                        // 半透明体素与不透明体素或同透明度邻居相接时剔除内壁，避免内部重影叠加
                        na == 255 || na == alpha
                    }
                };

                let hide_col_neg = neighbor_occludes(col as i32 - 1, row as i32);
                let hide_col_pos = neighbor_occludes(col as i32 + 1, row as i32);
                let hide_row_neg = neighbor_occludes(col as i32, row as i32 - 1);
                let hide_row_pos = neighbor_occludes(col as i32, row as i32 + 1);

                // 映射到局部空间的体素盒 [vmin, vmax] 以及 6 个面的剔除掩码
                let (vmin, vmax, cull) = voxel_box_and_cull(
                    face,
                    spec.inner_min,
                    spec.inner_max,
                    (step_x, step_y, step_z),
                    t,
                    (col, row),
                    (fw, fh),
                    (hide_col_neg, hide_col_pos, hide_row_neg, hide_row_pos),
                );

                let uv = Vec2::new((tx as f32 + 0.5) / TEX_SIZE, (ty as f32 + 0.5) / TEX_SIZE);
                push_culled_voxel_cube(dst, vmin, vmax, uv, cull);
            }
        }
    }
}

/// 返回该面在 64×64 纹理上的像素矩形 `(u, v, width, height)`。
fn face_tex_rect(face: BoxFace, u0: u32, v0: u32, w: u32, h: u32, d: u32) -> (u32, u32, u32, u32) {
    match face {
        BoxFace::Top => (u0 + d, v0, w, d),
        BoxFace::Bottom => (u0 + d + w, v0, w, d),
        BoxFace::Right => (u0, v0 + d, d, h),
        BoxFace::Front => (u0 + d, v0 + d, w, h),
        BoxFace::Left => (u0 + d + w, v0 + d, d, h),
        BoxFace::Back => (u0 + d + w + d, v0 + d, w, h),
    }
}

/// 6 个局部坐标轴方向的剔除标记：`[+Z, -Z, -X, +X, +Y, -Y]`。
type FaceCullMask = [bool; 6];

/// 计算单个外层像素体素在骨骼局部空间的 `[min, max]` 坐标与 6 面剔除掩码。
#[allow(clippy::too_many_arguments)]
fn voxel_box_and_cull(
    face: BoxFace,
    imin: Vec3,
    imax: Vec3,
    (sx, sy, sz): (f32, f32, f32),
    t: f32,
    (col, row): (u32, u32),
    (fw, fh): (u32, u32),
    (hide_c_neg, hide_c_pos, hide_r_neg, hide_r_pos): (bool, bool, bool, bool),
) -> (Vec3, Vec3, FaceCullMask) {
    let c = col as f32;
    let r = row as f32;
    let w_f = fw as f32;
    let h_f = fh as f32;

    // 所有体素紧贴内层实体盒外表面向外挤出厚度 `t`，贴近内层的一面直接剔除（避免重叠绘制）
    match face {
        BoxFace::Front => {
            // +Z 面：col 沿 +X，row 沿 -Y
            let x0 = imin.x + c * sx;
            let y1 = imax.y - r * sy;
            let vmin = Vec3::new(x0, y1 - sy, imax.z);
            let vmax = Vec3::new(x0 + sx, y1, imax.z + t);
            // [+Z, -Z(内侧), -X, +X, +Y, -Y]
            (
                vmin,
                vmax,
                [false, true, hide_c_neg, hide_c_pos, hide_r_neg, hide_r_pos],
            )
        }
        BoxFace::Back => {
            // -Z 面：col 沿 -X，row 沿 -Y
            let x1 = imax.x - c * sx;
            let y1 = imax.y - r * sy;
            let vmin = Vec3::new(x1 - sx, y1 - sy, imin.z - t);
            let vmax = Vec3::new(x1, y1, imin.z);
            // [+Z(内侧), -Z, -X(col+1), +X(col-1), +Y(row-1), -Y(row+1)]
            (
                vmin,
                vmax,
                [true, false, hide_c_pos, hide_c_neg, hide_r_neg, hide_r_pos],
            )
        }
        BoxFace::Right => {
            // -X 面：col 沿 +Z，row 沿 -Y
            let z0 = imin.z + c * sz;
            let y1 = imax.y - r * sy;
            let vmin = Vec3::new(imin.x - t, y1 - sy, z0);
            let vmax = Vec3::new(imin.x, y1, z0 + sz);
            // [+Z(col+1), -Z(col-1), -X, +X(内侧), +Y(row-1), -Y(row+1)]
            (
                vmin,
                vmax,
                [hide_c_pos, hide_c_neg, false, true, hide_r_neg, hide_r_pos],
            )
        }
        BoxFace::Left => {
            // +X 面：col 沿 -Z，row 沿 -Y
            let z1 = imax.z - c * sz;
            let y1 = imax.y - r * sy;
            let vmin = Vec3::new(imax.x, y1 - sy, z1 - sz);
            let vmax = Vec3::new(imax.x + t, y1, z1);
            // [+Z(col-1), -Z(col+1), -X(内侧), +X, +Y(row-1), -Y(row+1)]
            (
                vmin,
                vmax,
                [hide_c_neg, hide_c_pos, true, false, hide_r_neg, hide_r_pos],
            )
        }
        BoxFace::Top => {
            // +Y 面：col 沿 +X，row 沿 +Z（纹理顶部对应 -Z，底部对应 +Z）
            let x0 = imin.x + c * sx;
            let z0 = imin.z + r * sz;
            let _ = (w_f, h_f);
            let vmin = Vec3::new(x0, imax.y, z0);
            let vmax = Vec3::new(x0 + sx, imax.y + t, z0 + sz);
            // [+Z(row+1), -Z(row-1), -X(col-1), +X(col+1), +Y, -Y(内侧)]
            (
                vmin,
                vmax,
                [hide_r_pos, hide_r_neg, hide_c_neg, hide_c_pos, false, true],
            )
        }
        BoxFace::Bottom => {
            // -Y 面：col 沿 +X，row 沿 -Z
            let x0 = imin.x + c * sx;
            let z1 = imax.z - r * sz;
            let vmin = Vec3::new(x0, imin.y - t, z1 - sz);
            let vmax = Vec3::new(x0 + sx, imin.y, z1);
            // [+Z(row-1), -Z(row+1), -X(col-1), +X(col+1), +Y(内侧), -Y]
            (
                vmin,
                vmax,
                [hide_r_neg, hide_r_pos, hide_c_neg, hide_c_pos, true, false],
            )
        }
    }
}

/// 发出一个带 6 面剔除掩码的单色体素小方块（所有可见面 CCW 朝外）。
fn push_culled_voxel_cube(
    out: &mut Vec<Triangle>,
    min: Vec3,
    max: Vec3,
    uv: Vec2,
    cull: FaceCullMask,
) {
    let emit = |out: &mut Vec<Triangle>, corners: [Vec3; 4], normal: Vec3| {
        let v = [
            Vertex {
                pos: corners[0],
                normal,
                uv,
            },
            Vertex {
                pos: corners[1],
                normal,
                uv,
            },
            Vertex {
                pos: corners[2],
                normal,
                uv,
            },
            Vertex {
                pos: corners[3],
                normal,
                uv,
            },
        ];
        out.push(Triangle {
            verts: [v[0], v[1], v[2]],
            is_overlay: true,
        });
        out.push(Triangle {
            verts: [v[0], v[2], v[3]],
            is_overlay: true,
        });
    };

    // +Z
    if !cull[0] {
        emit(
            out,
            [
                Vec3::new(min.x, min.y, max.z),
                Vec3::new(max.x, min.y, max.z),
                Vec3::new(max.x, max.y, max.z),
                Vec3::new(min.x, max.y, max.z),
            ],
            Vec3::Z,
        );
    }
    // -Z
    if !cull[1] {
        emit(
            out,
            [
                Vec3::new(max.x, min.y, min.z),
                Vec3::new(min.x, min.y, min.z),
                Vec3::new(min.x, max.y, min.z),
                Vec3::new(max.x, max.y, min.z),
            ],
            Vec3::NEG_Z,
        );
    }
    // -X
    if !cull[2] {
        emit(
            out,
            [
                Vec3::new(min.x, min.y, min.z),
                Vec3::new(min.x, min.y, max.z),
                Vec3::new(min.x, max.y, max.z),
                Vec3::new(min.x, max.y, min.z),
            ],
            Vec3::NEG_X,
        );
    }
    // +X
    if !cull[3] {
        emit(
            out,
            [
                Vec3::new(max.x, min.y, max.z),
                Vec3::new(max.x, min.y, min.z),
                Vec3::new(max.x, max.y, min.z),
                Vec3::new(max.x, max.y, max.z),
            ],
            Vec3::X,
        );
    }
    // +Y
    if !cull[4] {
        emit(
            out,
            [
                Vec3::new(min.x, max.y, max.z),
                Vec3::new(max.x, max.y, max.z),
                Vec3::new(max.x, max.y, min.z),
                Vec3::new(min.x, max.y, min.z),
            ],
            Vec3::Y,
        );
    }
    // -Y
    if !cull[5] {
        emit(
            out,
            [
                Vec3::new(min.x, min.y, min.z),
                Vec3::new(max.x, min.y, min.z),
                Vec3::new(max.x, min.y, max.z),
                Vec3::new(min.x, min.y, max.z),
            ],
            Vec3::NEG_Y,
        );
    }
}

/// 检测高清皮肤指定外层矩形区域内是否存在半透明像素（`1..=254`）。
pub(crate) fn region_has_translucent(
    texture: &SkinTexture,
    (u0, v0): (u32, u32),
    (w, h, d): (u32, u32, u32),
) -> bool {
    let scale = (texture.width() / STANDARD_SKIN_SIZE).max(1);
    let rx0 = u0.saturating_mul(scale);
    let ry0 = v0.saturating_mul(scale);
    let rw = (2 * d + 2 * w).saturating_mul(scale);
    let rh = (d + h).saturating_mul(scale);

    for y in ry0..ry0.saturating_add(rh).min(texture.height()) {
        for x in rx0..rx0.saturating_add(rw).min(texture.width()) {
            let a = texture.pixel(x, y)[3];
            if a > 0 && a < 255 {
                return true;
            }
        }
    }
    false
}

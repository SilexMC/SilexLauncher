//! 标准 Mojang 长方体与披风网格几何构建器。

use glam::{Vec2, Vec3};

use super::{BoneId, PX, PartMesh, Triangle, Vertex};
use crate::texture::{STANDARD_CAPE_HEIGHT, STANDARD_CAPE_WIDTH};

/// 构建标准 Mojang `64×32` 披风盒网格（外侧徽章面朝 `-Z`，内衬面朝 `+Z`）。
pub(super) fn build_cape_part() -> PartMesh {
    let mut tris = Vec::with_capacity(12);
    let min = Vec3::new(-5.0 * PX, -16.0 * PX, -PX);
    let max = Vec3::new(5.0 * PX, 0.0, 0.0);
    let tex_size = (STANDARD_CAPE_WIDTH as f32, STANDARD_CAPE_HEIGHT as f32);

    // 披风外侧主面 (-Z)、内衬面 (+Z)、右/左边缘 (-X/+X)、顶/底边 (+Y/-Y)
    push_uv_quad(
        &mut tris,
        [
            Vec3::new(max.x, min.y, min.z),
            Vec3::new(min.x, min.y, min.z),
            Vec3::new(min.x, max.y, min.z),
            Vec3::new(max.x, max.y, min.z),
        ],
        (1.0, 1.0, 10.0, 16.0),
        tex_size,
        Vec3::NEG_Z,
        false,
    );
    push_uv_quad(
        &mut tris,
        [
            Vec3::new(min.x, min.y, max.z),
            Vec3::new(max.x, min.y, max.z),
            Vec3::new(max.x, max.y, max.z),
            Vec3::new(min.x, max.y, max.z),
        ],
        (12.0, 1.0, 10.0, 16.0),
        tex_size,
        Vec3::Z,
        false,
    );
    push_uv_quad(
        &mut tris,
        [
            Vec3::new(min.x, min.y, min.z),
            Vec3::new(min.x, min.y, max.z),
            Vec3::new(min.x, max.y, max.z),
            Vec3::new(min.x, max.y, min.z),
        ],
        (11.0, 1.0, 1.0, 16.0),
        tex_size,
        Vec3::NEG_X,
        false,
    );
    push_uv_quad(
        &mut tris,
        [
            Vec3::new(max.x, min.y, max.z),
            Vec3::new(max.x, min.y, min.z),
            Vec3::new(max.x, max.y, min.z),
            Vec3::new(max.x, max.y, max.z),
        ],
        (0.0, 1.0, 1.0, 16.0),
        tex_size,
        Vec3::X,
        false,
    );
    push_uv_quad(
        &mut tris,
        [
            Vec3::new(min.x, max.y, max.z),
            Vec3::new(max.x, max.y, max.z),
            Vec3::new(max.x, max.y, min.z),
            Vec3::new(min.x, max.y, min.z),
        ],
        (1.0, 0.0, 10.0, 1.0),
        tex_size,
        Vec3::Y,
        false,
    );
    push_uv_quad(
        &mut tris,
        [
            Vec3::new(min.x, min.y, min.z),
            Vec3::new(max.x, min.y, min.z),
            Vec3::new(max.x, min.y, max.z),
            Vec3::new(min.x, min.y, max.z),
        ],
        (11.0, 0.0, 10.0, 1.0),
        tex_size,
        Vec3::NEG_Y,
        false,
    );

    PartMesh {
        bone: BoneId::Cape,
        // 相对 Body 腰部枢轴的局部挂点：背部肩胛 (0, +11.8px, -2.1px)
        pivot: Vec3::new(0.0, 11.8 * PX, -2.1 * PX),
        opaque_tris: tris,
        translucent_tris: Vec::new(),
    }
}

/// 将标准 Mojang 展开布局的长方体写入三角形列表（所有面均严格 CCW 朝外）。
pub(super) fn push_mc_box(
    out: &mut Vec<Triangle>,
    min: Vec3,
    max: Vec3,
    (u0, v0): (f32, f32),
    (w, h, d): (f32, f32, f32),
    tex_size: (f32, f32),
    is_overlay: bool,
) {
    // 正面 (+Z)
    push_uv_quad(
        out,
        [
            Vec3::new(min.x, min.y, max.z),
            Vec3::new(max.x, min.y, max.z),
            Vec3::new(max.x, max.y, max.z),
            Vec3::new(min.x, max.y, max.z),
        ],
        (u0 + d, v0 + d, w, h),
        tex_size,
        Vec3::Z,
        is_overlay,
    );
    // 背面 (-Z)
    push_uv_quad(
        out,
        [
            Vec3::new(max.x, min.y, min.z),
            Vec3::new(min.x, min.y, min.z),
            Vec3::new(min.x, max.y, min.z),
            Vec3::new(max.x, max.y, min.z),
        ],
        (u0 + d + w + d, v0 + d, w, h),
        tex_size,
        Vec3::NEG_Z,
        is_overlay,
    );
    // 右侧面 (-X)
    push_uv_quad(
        out,
        [
            Vec3::new(min.x, min.y, min.z),
            Vec3::new(min.x, min.y, max.z),
            Vec3::new(min.x, max.y, max.z),
            Vec3::new(min.x, max.y, min.z),
        ],
        (u0, v0 + d, d, h),
        tex_size,
        Vec3::NEG_X,
        is_overlay,
    );
    // 左侧面 (+X)
    push_uv_quad(
        out,
        [
            Vec3::new(max.x, min.y, max.z),
            Vec3::new(max.x, min.y, min.z),
            Vec3::new(max.x, max.y, min.z),
            Vec3::new(max.x, max.y, max.z),
        ],
        (u0 + d + w, v0 + d, d, h),
        tex_size,
        Vec3::X,
        is_overlay,
    );
    // 顶面 (+Y)
    push_uv_quad(
        out,
        [
            Vec3::new(min.x, max.y, max.z),
            Vec3::new(max.x, max.y, max.z),
            Vec3::new(max.x, max.y, min.z),
            Vec3::new(min.x, max.y, min.z),
        ],
        (u0 + d, v0, w, d),
        tex_size,
        Vec3::Y,
        is_overlay,
    );
    // 底面 (-Y)
    push_uv_quad(
        out,
        [
            Vec3::new(min.x, min.y, min.z),
            Vec3::new(max.x, min.y, min.z),
            Vec3::new(max.x, min.y, max.z),
            Vec3::new(min.x, min.y, max.z),
        ],
        (u0 + d + w, v0, w, d),
        tex_size,
        Vec3::NEG_Y,
        is_overlay,
    );
}

fn push_uv_quad(
    out: &mut Vec<Triangle>,
    corners: [Vec3; 4],
    (rx, ry, rw, rh): (f32, f32, f32, f32),
    (tex_w, tex_h): (f32, f32),
    normal: Vec3,
    is_overlay: bool,
) {
    let ua = rx / tex_w;
    let va = ry / tex_h;
    let ub = (rx + rw) / tex_w;
    let vb = (ry + rh) / tex_h;
    let uvs = [
        Vec2::new(ua, vb),
        Vec2::new(ub, vb),
        Vec2::new(ub, va),
        Vec2::new(ua, va),
    ];
    let v = [
        Vertex {
            pos: corners[0],
            normal,
            uv: uvs[0],
        },
        Vertex {
            pos: corners[1],
            normal,
            uv: uvs[1],
        },
        Vertex {
            pos: corners[2],
            normal,
            uv: uvs[2],
        },
        Vertex {
            pos: corners[3],
            normal,
            uv: uvs[3],
        },
    ];
    out.push(Triangle {
        verts: [v[0], v[1], v[2]],
        is_overlay,
    });
    out.push(Triangle {
        verts: [v[0], v[2], v[3]],
        is_overlay,
    });
}

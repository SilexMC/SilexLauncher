//! 轴对齐盒共享面发射原语、标准 Mojang 长方体与披风网格几何构建器。

use glam::{Vec2, Vec3};

use super::types::{BoneId, PX, PartMesh, Triangle, Vertex};

/// 轴对齐盒的六个外表面（顺序与剔除掩码 `[+Z, -Z, -X, +X, +Y, -Y]` 一一对应）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum BoxFace {
    /// 正面（`+Z`）。
    Front,
    /// 背面（`-Z`）。
    Back,
    /// 右侧面（`-X`，观察者视角左侧）。
    Right,
    /// 左侧面（`+X`，观察者视角右侧）。
    Left,
    /// 顶面（`+Y`）。
    Top,
    /// 底面（`-Y`）。
    Bottom,
}

impl BoxFace {
    /// 全部六个盒面的固定遍历顺序。
    pub(super) const ALL: [Self; 6] = [
        Self::Front,
        Self::Back,
        Self::Right,
        Self::Left,
        Self::Top,
        Self::Bottom,
    ];

    /// 返回该面在 6 面剔除掩码中的数组索引。
    #[inline]
    pub(super) const fn index(self) -> usize {
        self as usize
    }

    /// 返回该面严格逆时针（CCW，朝外）的四个角点坐标与单位法线。
    #[inline]
    pub(super) fn corners_and_normal(self, min: Vec3, max: Vec3) -> ([Vec3; 4], Vec3) {
        match self {
            Self::Front => (
                [
                    Vec3::new(min.x, min.y, max.z),
                    Vec3::new(max.x, min.y, max.z),
                    Vec3::new(max.x, max.y, max.z),
                    Vec3::new(min.x, max.y, max.z),
                ],
                Vec3::Z,
            ),
            Self::Back => (
                [
                    Vec3::new(max.x, min.y, min.z),
                    Vec3::new(min.x, min.y, min.z),
                    Vec3::new(min.x, max.y, min.z),
                    Vec3::new(max.x, max.y, min.z),
                ],
                Vec3::NEG_Z,
            ),
            Self::Right => (
                [
                    Vec3::new(min.x, min.y, min.z),
                    Vec3::new(min.x, min.y, max.z),
                    Vec3::new(min.x, max.y, max.z),
                    Vec3::new(min.x, max.y, min.z),
                ],
                Vec3::NEG_X,
            ),
            Self::Left => (
                [
                    Vec3::new(max.x, min.y, max.z),
                    Vec3::new(max.x, min.y, min.z),
                    Vec3::new(max.x, max.y, min.z),
                    Vec3::new(max.x, max.y, max.z),
                ],
                Vec3::X,
            ),
            Self::Top => (
                [
                    Vec3::new(min.x, max.y, max.z),
                    Vec3::new(max.x, max.y, max.z),
                    Vec3::new(max.x, max.y, min.z),
                    Vec3::new(min.x, max.y, min.z),
                ],
                Vec3::Y,
            ),
            Self::Bottom => (
                [
                    Vec3::new(min.x, min.y, min.z),
                    Vec3::new(max.x, min.y, min.z),
                    Vec3::new(max.x, min.y, max.z),
                    Vec3::new(min.x, min.y, max.z),
                ],
                Vec3::NEG_Y,
            ),
        }
    }
}

/// 将指定轴对齐盒面按两个逆时针（CCW，朝外）三角形写入输出列表。
#[inline]
pub(super) fn push_box_face(
    out: &mut Vec<Triangle>,
    face: BoxFace,
    min: Vec3,
    max: Vec3,
    uvs: [Vec2; 4],
    is_overlay: bool,
) {
    let (corners, normal) = face.corners_and_normal(min, max);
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

/// 构建标准 Mojang `64×32` 披风盒网格（外侧徽章面朝 `-Z`，内衬面朝 `+Z`）。
pub(super) fn build_cape_part(tex_size: (f32, f32)) -> PartMesh {
    let mut tris = Vec::with_capacity(12);
    let min = Vec3::new(-5.0 * PX, -16.0 * PX, -PX);
    let max = Vec3::new(5.0 * PX, 0.0, 0.0);

    let faces = [
        (BoxFace::Back, (1.0, 1.0, 10.0, 16.0)),
        (BoxFace::Front, (12.0, 1.0, 10.0, 16.0)),
        (BoxFace::Right, (11.0, 1.0, 1.0, 16.0)),
        (BoxFace::Left, (0.0, 1.0, 1.0, 16.0)),
        (BoxFace::Top, (1.0, 0.0, 10.0, 1.0)),
        (BoxFace::Bottom, (11.0, 0.0, 10.0, 1.0)),
    ];
    for (face, rect) in faces {
        push_uv_quad(
            &mut tris,
            &UvQuadSpec {
                face,
                min,
                max,
                rect,
                tex_size,
                is_overlay: false,
                flip_u: false,
            },
        );
    }

    PartMesh {
        bone: BoneId::Cape,
        // 相对 Body 腰部枢轴的局部挂点：背部肩胛 (0, +11.8px, -2.1px)
        pivot: Vec3::new(0.0, 11.8 * PX, -2.1 * PX),
        opaque_tris: tris,
        translucent_tris: Vec::new(),
    }
}

/// 标准 Mojang 展开布局长方体的构建参数。
#[derive(Debug, Clone, Copy)]
pub(super) struct McBoxSpec {
    /// 盒体最小点（骨骼局部空间）。
    pub min: Vec3,
    /// 盒体最大点（骨骼局部空间）。
    pub max: Vec3,
    /// 纹理展开图左上角原点 `(u0, v0)`。
    pub uv_origin: (f32, f32),
    /// 盒体像素尺寸 `(w, h, d)`。
    pub dims: (f32, f32, f32),
    /// 目标纹理总宽高 `(tex_w, tex_h)`。
    pub tex_size: (f32, f32),
    /// 是否属于皮肤外层或盔甲叠加层（启用 Alpha Cutout）。
    pub is_overlay: bool,
    /// 是否沿 X 轴水平镜像 UV（用于共享右侧贴图的左臂、左腿盔甲）。
    pub mirror_x: bool,
}

/// 单个纹理矩形盒面的构建参数。
#[derive(Debug, Clone, Copy)]
struct UvQuadSpec {
    face: BoxFace,
    min: Vec3,
    max: Vec3,
    rect: (f32, f32, f32, f32),
    tex_size: (f32, f32),
    is_overlay: bool,
    flip_u: bool,
}

/// 将标准 Mojang 展开布局的长方体写入三角形列表（所有面均严格 CCW 朝外）。
pub(super) fn push_mc_box(out: &mut Vec<Triangle>, spec: &McBoxSpec) {
    let (u0, v0) = spec.uv_origin;
    let (w, h, d) = spec.dims;
    let (right_rect, left_rect) = if spec.mirror_x {
        ((u0 + d + w, v0 + d, d, h), (u0, v0 + d, d, h))
    } else {
        ((u0, v0 + d, d, h), (u0 + d + w, v0 + d, d, h))
    };
    let faces = [
        (BoxFace::Front, (u0 + d, v0 + d, w, h)),
        (BoxFace::Back, (u0 + d + w + d, v0 + d, w, h)),
        (BoxFace::Right, right_rect),
        (BoxFace::Left, left_rect),
        (BoxFace::Top, (u0 + d, v0, w, d)),
        (BoxFace::Bottom, (u0 + d + w, v0, w, d)),
    ];
    for (face, rect) in faces {
        push_uv_quad(
            out,
            &UvQuadSpec {
                face,
                min: spec.min,
                max: spec.max,
                rect,
                tex_size: spec.tex_size,
                is_overlay: spec.is_overlay,
                flip_u: spec.mirror_x,
            },
        );
    }
}

/// 将纹理像素矩形映射到指定轴对齐盒面并写入两个 CCW 三角形。
fn push_uv_quad(out: &mut Vec<Triangle>, spec: &UvQuadSpec) {
    let (rx, ry, rw, rh) = spec.rect;
    let (tex_w, tex_h) = spec.tex_size;
    let ua = rx / tex_w;
    let va = ry / tex_h;
    let ub = (rx + rw) / tex_w;
    let vb = (ry + rh) / tex_h;
    let (u_left, u_right) = if spec.flip_u { (ub, ua) } else { (ua, ub) };
    let uvs = [
        Vec2::new(u_left, vb),
        Vec2::new(u_right, vb),
        Vec2::new(u_right, va),
        Vec2::new(u_left, va),
    ];
    push_box_face(out, spec.face, spec.min, spec.max, uvs, spec.is_overlay);
}

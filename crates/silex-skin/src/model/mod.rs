//! Minecraft 玩家 3D 模型几何与骨骼定义（Classic 4px / Slim 3px / 披风）。
//!
//! 坐标系约定（右手系）：
//! - `+Y` 向上，角色总高 `32px = 2.0` 世界单位（脚底 `y = -1.0`，头顶 `y = +1.0`）。
//! - `+Z` 朝向正前方（屏幕外侧观察者方向）。
//! - `-X` 为角色右侧（正面观察时的屏幕左侧），`+X` 为角色左侧（正面观察时的屏幕右侧）。

mod geometry;

use glam::{Mat4, Vec2, Vec3};

use self::geometry::{build_cape_part, push_mc_box};
use crate::texture::SkinTexture;
use crate::voxel::{VoxelLayerSpec, append_voxel_outer_layer, region_has_translucent};

/// 1 Minecraft 像素对应的世界单位长度（32px = 2.0 单位）。
pub(super) const PX: f32 = 1.0 / 16.0;
const TEX_SIZE: f32 = 64.0;

/// 玩家手臂模型变体。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SkinVariant {
    /// 经典宽臂模型（手臂宽 4 像素，如 Steve）。
    #[default]
    Classic,
    /// 纤细手臂模型（手臂宽 3 像素，如 Alex）。
    Slim,
}

/// 玩家骨骼部件标识。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum BoneId {
    /// 头部（挂在 `Body` 上，枢轴位于颈部底部）。
    Head,
    /// 躯干（枢轴位于腰髋部，带动头、双臂与披风联动）。
    Body,
    /// 右臂（挂在 `Body` 上，枢轴位于右肩关节）。
    RightArm,
    /// 左臂（挂在 `Body` 上，枢轴位于左肩关节）。
    LeftArm,
    /// 右腿（挂在根节点，枢轴位于右髋关节）。
    RightLeg,
    /// 左腿（挂在根节点，枢轴位于左髋关节）。
    LeftLeg,
    /// 披风（挂在 `Body` 上，枢轴位于背部肩胛上沿）。
    Cape,
}

impl BoneId {
    /// 该骨骼是否作为 `Body` 的子骨骼继承上半身变换。
    #[must_use]
    #[inline]
    pub fn is_child_of_body(self) -> bool {
        matches!(
            self,
            Self::Head | Self::RightArm | Self::LeftArm | Self::Cape
        )
    }
}

/// 渲染顶点（位于所属骨骼的局部空间）。
#[derive(Debug, Clone, Copy)]
pub struct Vertex {
    /// 局部空间 3D 坐标。
    pub pos: Vec3,
    /// 局部空间单位法线。
    pub normal: Vec3,
    /// 归一化 UV 坐标（`[0.0, 1.0]`，左上角为原点）。
    pub uv: Vec2,
}

/// 单个渲染三角形。
#[derive(Debug, Clone, Copy)]
pub struct Triangle {
    /// 三个按逆时针（CCW，朝外）排列的顶点。
    pub verts: [Vertex; 3],
    /// 是否属于外层叠加区域（允许 alpha cutout / 半透明）。
    pub is_overlay: bool,
}

/// 单个骨骼部件的局部静态网格（切换皮肤或变体时构建一次，跨帧复用）。
#[derive(Debug, Clone)]
pub struct PartMesh {
    /// 所属骨骼标识。
    pub bone: BoneId,
    /// 骨骼枢轴在角色模型空间中的基准偏移。
    pub pivot: Vec3,
    /// 不透明三角形列表（Pass 1，写入 Z-Buffer）。
    pub opaque_tris: Vec<Triangle>,
    /// 半透明三角形列表（Pass 2，深度测试不写深度 + 预乘 Source-Over 混合）。
    pub translucent_tris: Vec<Triangle>,
}

/// 单个骨骼的局部姿态变换（相对于默认站姿）。
#[derive(Debug, Clone, Copy)]
pub struct Pose {
    /// 头部局部变换矩阵。
    pub head: Mat4,
    /// 躯干局部变换矩阵。
    pub body: Mat4,
    /// 右臂局部变换矩阵。
    pub right_arm: Mat4,
    /// 左臂局部变换矩阵。
    pub left_arm: Mat4,
    /// 右腿局部变换矩阵。
    pub right_leg: Mat4,
    /// 左腿局部变换矩阵。
    pub left_leg: Mat4,
    /// 披风局部变换矩阵（默认带轻微后倾，避免穿模躯干）。
    pub cape: Mat4,
}

impl Default for Pose {
    fn default() -> Self {
        Self::identity()
    }
}

impl Pose {
    /// 静止默认站姿（披风自然轻微后倾）。
    #[must_use]
    pub fn identity() -> Self {
        Self {
            head: Mat4::IDENTITY,
            body: Mat4::IDENTITY,
            right_arm: Mat4::IDENTITY,
            left_arm: Mat4::IDENTITY,
            right_leg: Mat4::IDENTITY,
            left_leg: Mat4::IDENTITY,
            cape: Mat4::from_rotation_x(0.18),
        }
    }

    /// 读取指定骨骼的局部姿态矩阵。
    #[must_use]
    #[inline]
    pub fn matrix_for(&self, bone: BoneId) -> Mat4 {
        match bone {
            BoneId::Head => self.head,
            BoneId::Body => self.body,
            BoneId::RightArm => self.right_arm,
            BoneId::LeftArm => self.left_arm,
            BoneId::RightLeg => self.right_leg,
            BoneId::LeftLeg => self.left_leg,
            BoneId::Cape => self.cape,
        }
    }
}

/// 完整的 Minecraft 玩家 3D 模型网格集合（含独立披风网格）。
#[derive(Debug, Clone)]
pub struct PlayerModel {
    variant: SkinVariant,
    used_voxel_outer: bool,
    parts: Vec<PartMesh>,
    cape_part: PartMesh,
}

impl PlayerModel {
    /// 构建指定变体的玩家基础模型（薄壳外层；若需 `64×64` 3D 立体外层请使用 [`Self::build_for_texture`]）。
    #[must_use]
    pub fn build(variant: SkinVariant) -> Self {
        Self::build_internal(variant, None)
    }

    /// 按指定变体与皮肤纹理构建最优玩家模型：
    /// - 标准 `64×64` 皮肤：启用 3D 立体外层体素化（含邻接面剔除与不透明/半透明分桶）；
    /// - 高清皮肤（`> 64×64`）：自动回退为原版膨胀薄壳外层，并在检测到半透明像素时走 Pass 2 混合。
    #[must_use]
    pub fn build_for_texture(variant: SkinVariant, texture: &SkinTexture) -> Self {
        Self::build_internal(variant, Some(texture))
    }

    fn build_internal(variant: SkinVariant, texture: Option<&SkinTexture>) -> Self {
        let use_voxel = texture.is_some_and(SkinTexture::is_standard_64x64);
        let arm_w_u32: u32 = match variant {
            SkinVariant::Classic => 4,
            SkinVariant::Slim => 3,
        };
        let arm_w = arm_w_u32 as f32;
        let half_arm = arm_w * 0.5;
        let arm_x_offset = (4.0 + half_arm) * PX;

        // 统一构建单个部位的内层实体盒 + 外层（体素或薄壳）
        let build_part = |bone: BoneId,
                          pivot: Vec3,
                          inner_min: Vec3,
                          inner_max: Vec3,
                          dims: (u32, u32, u32),
                          inner_uv: (u32, u32),
                          outer_uv: (u32, u32),
                          inflate_px: f32|
         -> PartMesh {
            let mut opaque_tris = Vec::with_capacity(64);
            let mut translucent_tris = Vec::new();
            let dims_f = (dims.0 as f32, dims.1 as f32, dims.2 as f32);

            // 1. 内层实体盒（始终不透明）
            push_mc_box(
                &mut opaque_tris,
                inner_min,
                inner_max,
                (inner_uv.0 as f32, inner_uv.1 as f32),
                dims_f,
                (TEX_SIZE, TEX_SIZE),
                false,
            );

            // 2. 外层：64×64 走 3D 立体体素化，高清或无纹理走膨胀薄壳
            if let Some(tex) = texture.filter(|_| use_voxel) {
                let spec = VoxelLayerSpec {
                    inner_min,
                    inner_max,
                    dims,
                    uv_origin: outer_uv,
                    thickness: inflate_px * PX,
                };
                append_voxel_outer_layer(&spec, tex, &mut opaque_tris, &mut translucent_tris);
            } else {
                let infl = Vec3::splat(inflate_px * PX);
                let target_tris =
                    if texture.is_some_and(|tex| region_has_translucent(tex, outer_uv, dims)) {
                        &mut translucent_tris
                    } else {
                        &mut opaque_tris
                    };
                push_mc_box(
                    target_tris,
                    inner_min - infl,
                    inner_max + infl,
                    (outer_uv.0 as f32, outer_uv.1 as f32),
                    dims_f,
                    (TEX_SIZE, TEX_SIZE),
                    true,
                );
            }

            PartMesh {
                bone,
                pivot,
                opaque_tris,
                translucent_tris,
            }
        };

        // 躯干枢轴位于腰髋部 (0, -4px, 0)；头、双臂与披风的 pivot 均为相对腰部的局部偏移
        let parts = vec![
            build_part(
                BoneId::Body,
                Vec3::new(0.0, -4.0 * PX, 0.0),
                Vec3::new(-4.0 * PX, 0.0, -2.0 * PX),
                Vec3::new(4.0 * PX, 12.0 * PX, 2.0 * PX),
                (8, 12, 4),
                (16, 16),
                (16, 32),
                0.28,
            ),
            build_part(
                BoneId::Head,
                Vec3::new(0.0, 12.0 * PX, 0.0),
                Vec3::new(-4.0 * PX, 0.0, -4.0 * PX),
                Vec3::new(4.0 * PX, 8.0 * PX, 4.0 * PX),
                (8, 8, 8),
                (0, 0),
                (32, 0),
                0.5,
            ),
            build_part(
                BoneId::RightArm,
                Vec3::new(-arm_x_offset, 10.0 * PX, 0.0),
                Vec3::new(-half_arm * PX, -10.0 * PX, -2.0 * PX),
                Vec3::new(half_arm * PX, 2.0 * PX, 2.0 * PX),
                (arm_w_u32, 12, 4),
                (40, 16),
                (40, 32),
                0.28,
            ),
            build_part(
                BoneId::LeftArm,
                Vec3::new(arm_x_offset, 10.0 * PX, 0.0),
                Vec3::new(-half_arm * PX, -10.0 * PX, -2.0 * PX),
                Vec3::new(half_arm * PX, 2.0 * PX, 2.0 * PX),
                (arm_w_u32, 12, 4),
                (32, 48),
                (48, 48),
                0.28,
            ),
            build_part(
                BoneId::RightLeg,
                Vec3::new(-2.0 * PX, -4.0 * PX, 0.0),
                Vec3::new(-2.0 * PX, -12.0 * PX, -2.0 * PX),
                Vec3::new(2.0 * PX, 0.0, 2.0 * PX),
                (4, 12, 4),
                (0, 16),
                (0, 32),
                0.28,
            ),
            build_part(
                BoneId::LeftLeg,
                Vec3::new(2.0 * PX, -4.0 * PX, 0.0),
                Vec3::new(-2.0 * PX, -12.0 * PX, -2.0 * PX),
                Vec3::new(2.0 * PX, 0.0, 2.0 * PX),
                (4, 12, 4),
                (16, 48),
                (0, 48),
                0.28,
            ),
        ];

        Self {
            variant,
            used_voxel_outer: use_voxel,
            parts,
            cape_part: build_cape_part(),
        }
    }

    /// 当前模型变体。
    #[must_use]
    pub fn variant(&self) -> SkinVariant {
        self.variant
    }

    /// 当前模型是否启用了 `64×64` 3D 外层立体体素化（高清皮肤返回 `false`）。
    #[must_use]
    pub fn uses_voxel_outer_layer(&self) -> bool {
        self.used_voxel_outer
    }

    /// 全部身体骨骼部件网格列表。
    #[must_use]
    pub fn parts(&self) -> &[PartMesh] {
        &self.parts
    }

    /// 独立披风骨骼部件网格。
    #[must_use]
    pub fn cape_part(&self) -> &PartMesh {
        &self.cape_part
    }
}

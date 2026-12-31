//! Minecraft 玩家 3D 模型（`PlayerModel`）构建器与各部位 UV / 枢轴表。

use glam::Vec3;

use super::geometry::{McBoxSpec, build_cape_part, push_mc_box};
use super::types::{BoneId, PX, PartMesh, SkinVariant};
use super::voxel::{VoxelLayerSpec, append_voxel_outer_layer, region_has_translucent};
use crate::texture::{STANDARD_CAPE_HEIGHT, STANDARD_CAPE_WIDTH, STANDARD_SKIN_SIZE, SkinTexture};

const TEX_SIZE: f32 = STANDARD_SKIN_SIZE as f32;
const CAPE_TEX_SIZE: (f32, f32) = (STANDARD_CAPE_WIDTH as f32, STANDARD_CAPE_HEIGHT as f32);

/// 完整的 Minecraft 玩家 3D 模型网格集合（含独立披风网格）。
#[derive(Debug, Clone)]
pub struct PlayerModel {
    variant: SkinVariant,
    #[cfg(test)]
    used_voxel_outer: bool,
    parts: Vec<PartMesh>,
    cape_part: PartMesh,
}

impl PlayerModel {
    /// 按指定变体与皮肤纹理构建最优玩家模型：
    /// - 标准 `64×64` 皮肤：启用 3D 立体外层体素化（含邻接面剔除与不透明/半透明分桶）；
    /// - 高清皮肤（`> 64×64`）：自动回退为原版膨胀薄壳外层，并在检测到半透明像素时走 Pass 2 混合。
    #[must_use]
    pub fn build_for_texture(variant: SkinVariant, texture: &SkinTexture) -> Self {
        let use_voxel = texture.is_standard_64x64();
        let arm_w_u32: u32 = match variant {
            SkinVariant::Classic => 4,
            SkinVariant::Slim => 3,
        };
        let half_arm = arm_w_u32 as f32 * 0.5;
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
                &McBoxSpec {
                    min: inner_min,
                    max: inner_max,
                    uv_origin: (inner_uv.0 as f32, inner_uv.1 as f32),
                    dims: dims_f,
                    tex_size: (TEX_SIZE, TEX_SIZE),
                    is_overlay: false,
                },
            );

            // 2. 外层：64×64 走 3D 立体体素化，高清皮肤走膨胀薄壳
            if use_voxel {
                let spec = VoxelLayerSpec {
                    inner_min,
                    inner_max,
                    dims,
                    uv_origin: outer_uv,
                    thickness: inflate_px * PX,
                };
                append_voxel_outer_layer(&spec, texture, &mut opaque_tris, &mut translucent_tris);
            } else {
                let infl = Vec3::splat(inflate_px * PX);
                let target_tris = if region_has_translucent(texture, outer_uv, dims) {
                    &mut translucent_tris
                } else {
                    &mut opaque_tris
                };
                push_mc_box(
                    target_tris,
                    &McBoxSpec {
                        min: inner_min - infl,
                        max: inner_max + infl,
                        uv_origin: (outer_uv.0 as f32, outer_uv.1 as f32),
                        dims: dims_f,
                        tex_size: (TEX_SIZE, TEX_SIZE),
                        is_overlay: true,
                    },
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
            #[cfg(test)]
            used_voxel_outer: use_voxel,
            parts,
            cape_part: build_cape_part(CAPE_TEX_SIZE),
        }
    }

    /// 当前模型变体。
    #[must_use]
    pub fn variant(&self) -> SkinVariant {
        self.variant
    }

    /// 当前模型是否启用了 `64×64` 3D 外层立体体素化（仅测试使用；高清皮肤返回 `false`）。
    #[cfg(test)]
    #[must_use]
    pub(super) fn uses_voxel_outer_layer(&self) -> bool {
        self.used_voxel_outer
    }

    /// 全部身体骨骼部件网格列表。
    #[must_use]
    pub(crate) fn parts(&self) -> &[PartMesh] {
        &self.parts
    }

    /// 独立披风骨骼部件网格。
    #[must_use]
    pub(crate) fn cape_part(&self) -> &PartMesh {
        &self.cape_part
    }
}

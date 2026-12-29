//! 玩家 3D 模型的核心数据类型与骨骼姿态定义。

use glam::{Mat4, Vec2, Vec3};

/// 1 Minecraft 像素对应的世界单位长度（32px = 2.0 单位）。
pub(super) const PX: f32 = 1.0 / 16.0;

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
pub(crate) enum BoneId {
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
    pub(crate) fn is_child_of_body(self) -> bool {
        matches!(
            self,
            Self::Head | Self::RightArm | Self::LeftArm | Self::Cape
        )
    }
}

/// 渲染顶点（位于所属骨骼的局部空间）。
#[derive(Debug, Clone, Copy)]
pub(crate) struct Vertex {
    /// 局部空间 3D 坐标。
    pub(crate) pos: Vec3,
    /// 局部空间单位法线。
    pub(crate) normal: Vec3,
    /// 归一化 UV 坐标（`[0.0, 1.0]`，左上角为原点）。
    pub(crate) uv: Vec2,
}

/// 单个渲染三角形。
#[derive(Debug, Clone, Copy)]
pub(crate) struct Triangle {
    /// 三个按逆时针（CCW，朝外）排列的顶点。
    pub(crate) verts: [Vertex; 3],
    /// 是否属于外层叠加区域（允许 alpha cutout / 半透明）。
    pub(crate) is_overlay: bool,
}

/// 单个骨骼部件的局部静态网格（切换皮肤或变体时构建一次，跨帧复用）。
#[derive(Debug, Clone)]
pub(crate) struct PartMesh {
    /// 所属骨骼标识。
    pub(crate) bone: BoneId,
    /// 骨骼枢轴在角色模型空间中的基准偏移。
    pub(crate) pivot: Vec3,
    /// 不透明三角形列表（Pass 1，写入 Z-Buffer）。
    pub(crate) opaque_tris: Vec<Triangle>,
    /// 半透明三角形列表（Pass 2，深度测试不写深度 + 预乘 Source-Over 混合）。
    pub(crate) translucent_tris: Vec<Triangle>,
}

/// 单个骨骼的局部姿态变换（相对于默认站姿）。
#[derive(Debug, Clone, Copy)]
pub struct Pose {
    /// 头部局部变换矩阵。
    pub(crate) head: Mat4,
    /// 躯干局部变换矩阵。
    pub(crate) body: Mat4,
    /// 右臂局部变换矩阵。
    pub(crate) right_arm: Mat4,
    /// 左臂局部变换矩阵。
    pub(crate) left_arm: Mat4,
    /// 右腿局部变换矩阵。
    pub(crate) right_leg: Mat4,
    /// 左腿局部变换矩阵。
    pub(crate) left_leg: Mat4,
    /// 披风局部变换矩阵（默认带轻微后倾，避免穿模躯干）。
    pub(crate) cape: Mat4,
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
    pub(crate) fn matrix_for(&self, bone: BoneId) -> Mat4 {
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

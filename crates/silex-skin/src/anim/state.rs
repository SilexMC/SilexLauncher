//! 骨骼姿态状态与平滑包络函数。
//!
//! 坐标系约定（右手系）：
//! - `+Y` 向上，`+Z` 朝向观察者，`-X` 为角色右侧，`+X` 为角色左侧；
//! - `Body` 枢轴位于腰髋部，带动 `Head` / `RightArm` / `LeftArm` / `Cape`；
//! - 对垂落四肢（沿 `-Y` 延伸）：`rx < 0` 向前抬起，`rx > 0` 向后摆动；
//! - 对 `RightArm`：`rz < 0` 向外侧展臂，`rz > 0` 向胸前内收；`LeftArm` 符号相反；
//! - 对 `Cape`：`rx > 0` 向背后扬起（保持 `>= 0.10` 以避免穿模躯干）。

use std::f32::consts::PI;

use glam::{EulerRot, Mat4, Quat, Vec3};

use crate::model::Pose;

/// 单个 Minecraft 像素对应的世界空间长度（`1/16` 格）。
pub(super) const PX: f32 = 1.0 / 16.0;

/// 单个骨骼的平滑插值姿态（平移 + 旋转四元数）。
#[derive(Debug, Clone, Copy)]
pub(super) struct BoneTransform {
    pub(super) translation: Vec3,
    pub(super) rotation: Quat,
}

impl Default for BoneTransform {
    fn default() -> Self {
        Self {
            translation: Vec3::ZERO,
            rotation: Quat::IDENTITY,
        }
    }
}

impl BoneTransform {
    pub(super) fn from_euler_yxz(ry: f32, rx: f32, rz: f32) -> Self {
        Self {
            translation: Vec3::ZERO,
            rotation: Quat::from_euler(EulerRot::YXZ, ry, rx, rz),
        }
    }

    pub(super) fn blend(self, other: Self, weight: f32) -> Self {
        let t = weight.clamp(0.0, 1.0);
        Self {
            translation: self.translation.lerp(other.translation, t),
            rotation: self.rotation.slerp(other.rotation, t),
        }
    }

    fn to_mat4(self) -> Mat4 {
        Mat4::from_rotation_translation(self.rotation, self.translation)
    }
}

/// 全部骨骼在某一时刻的局部姿态快照。
#[derive(Debug, Clone, Copy, Default)]
pub(super) struct SkeletonState {
    pub(super) head: BoneTransform,
    pub(super) body: BoneTransform,
    pub(super) right_arm: BoneTransform,
    pub(super) left_arm: BoneTransform,
    pub(super) right_leg: BoneTransform,
    pub(super) left_leg: BoneTransform,
    pub(super) cape: BoneTransform,
}

impl SkeletonState {
    pub(super) fn blend(self, other: Self, weight: f32) -> Self {
        Self {
            head: self.head.blend(other.head, weight),
            body: self.body.blend(other.body, weight),
            right_arm: self.right_arm.blend(other.right_arm, weight),
            left_arm: self.left_arm.blend(other.left_arm, weight),
            right_leg: self.right_leg.blend(other.right_leg, weight),
            left_leg: self.left_leg.blend(other.left_leg, weight),
            cape: self.cape.blend(other.cape, weight),
        }
    }

    pub(super) fn to_pose(self) -> Pose {
        Pose {
            head: self.head.to_mat4(),
            body: self.body.to_mat4(),
            right_arm: self.right_arm.to_mat4(),
            left_arm: self.left_arm.to_mat4(),
            right_leg: self.right_leg.to_mat4(),
            left_leg: self.left_leg.to_mat4(),
            cape: self.cape.to_mat4(),
        }
    }
}

/// 三次平滑阶跃函数，输入将被钳制到 `[0.0, 1.0]`。
#[inline]
pub(super) fn smoothstep(x: f32) -> f32 {
    let t = x.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// `[0, 1]` 上的单峰平滑钟形包络（两端为 0，中点为 1）。
#[inline]
pub(super) fn bell(u: f32) -> f32 {
    (u.clamp(0.0, 1.0) * PI).sin()
}

/// 区间 `[start, end]` 上的局部平滑钟形包络。
#[inline]
pub(super) fn segment_bell(u: f32, start: f32, end: f32) -> f32 {
    if u <= start || u >= end || end <= start {
        return 0.0;
    }
    (smoothstep((u - start) / (end - start)) * PI).sin()
}

/// 带平台保持段的平滑梯形包络（`0 -> rise` 淡入，`rise -> fall` 保持 1，`fall -> 1` 淡出）。
#[inline]
pub(super) fn plateau(u: f32, rise: f32, fall: f32) -> f32 {
    if u < rise {
        smoothstep(u / rise.max(1e-4))
    } else if u > fall {
        smoothstep((1.0 - u) / (1.0 - fall).max(1e-4))
    } else {
        1.0
    }
}

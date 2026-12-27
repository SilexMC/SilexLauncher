//! 骨骼姿态数学求值（基础呼吸、8 套待机小动作与点击互动轻跳）。
//!
//! 坐标系约定（右手系）：
//! - `+Y` 向上，`+Z` 朝向观察者，`-X` 为角色右侧，`+X` 为角色左侧；
//! - `Body` 枢轴位于腰髋部，带动 `Head` / `RightArm` / `LeftArm` / `Cape`；
//! - 对垂落四肢（沿 `-Y` 延伸）：`rx < 0` 向前抬起，`rx > 0` 向后摆动；
//! - 对 `RightArm`：`rz < 0` 向外侧展臂，`rz > 0` 向胸前内收；`LeftArm` 符号相反；
//! - 对 `Cape`：`rx > 0` 向背后扬起（保持 `>= 0.10` 以避免穿模躯干）。

use std::f32::consts::{PI, TAU};

use glam::{EulerRot, Mat4, Quat, Vec3};

use super::IdleAnimation;
use crate::model::Pose;

const PX: f32 = 1.0 / 16.0;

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
    fn from_euler_yxz(ry: f32, rx: f32, rz: f32) -> Self {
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

/// 计算基础 `idle` 呼吸与自然重心微动（上半身带动头、手、披风联动）。
pub(super) fn eval_base_idle(t: f32) -> SkeletonState {
    let breath = (t * TAU / 3.0).sin();
    let sway = (t * TAU / 4.8).sin();
    let slow_shift = (t * TAU / 7.2).sin();

    // 躯干从腰部轻微起伏与左右重心微倾
    let mut body =
        BoneTransform::from_euler_yxz(slow_shift * 0.045, 0.02 + breath * 0.022, sway * 0.028);
    body.translation.y = breath * 0.16 * PX;

    // 头部在躯干基础上做反向补偿 + 柔和注视感
    let head = BoneTransform::from_euler_yxz(
        -slow_shift * 0.06 + (t * TAU / 8.5).sin() * 0.05,
        -0.02 + breath * 0.028,
        -sway * 0.035 + 0.015,
    );

    // 双臂放松微张，随呼吸与重心反向微摆
    let arm_out = 0.065 + breath * 0.028;
    let right_arm = BoneTransform::from_euler_yxz(0.0, -0.04 + sway * 0.055, -arm_out);
    let left_arm = BoneTransform::from_euler_yxz(0.0, 0.04 - sway * 0.055, arm_out);

    // 双腿保持微错落自然站姿，不僵硬并拢
    let right_leg = BoneTransform::from_euler_yxz(-0.04, 0.03, -0.02);
    let left_leg = BoneTransform::from_euler_yxz(0.04, -0.03, 0.02);

    // 披风自然轻扬起伏
    let cape_flutter = 0.16 + (t * TAU / 2.8).sin() * 0.05 + (t * TAU / 1.65).cos() * 0.02;
    let cape = BoneTransform::from_euler_yxz(0.0, cape_flutter, sway * 0.025);

    SkeletonState {
        head,
        body,
        right_arm,
        left_arm,
        right_leg,
        left_leg,
        cape,
    }
}

/// 计算一次性随机待机小动作姿态（`u` 为 `[0.0, 1.0]` 归一化进度）。
pub(super) fn eval_sub_idle(kind: IdleAnimation, u: f32, base: SkeletonState) -> SkeletonState {
    match kind {
        IdleAnimation::LookAround => eval_look_around(u, base),
        IdleAnimation::LeanAndInspect => eval_lean_and_inspect(u, base),
        IdleAnimation::HandsOnHips => eval_hands_on_hips(u, base),
        IdleAnimation::FriendlyWave => eval_friendly_wave(u, base),
        IdleAnimation::RelaxedStretch => eval_relaxed_stretch(u, base),
        IdleAnimation::FootTap => eval_foot_tap(u, base),
        IdleAnimation::CuriousHeadTilt => eval_curious_head_tilt(u, base),
        IdleAnimation::HeroicShift => eval_heroic_shift(u, base),
    }
}

/// 1. 环顾四周（源自 Axolotl `idle_sub_2`：左右张望 + 脚部轻换重心）。
fn eval_look_around(u: f32, mut s: SkeletonState) -> SkeletonState {
    let left_phase = segment_bell(u, 0.0, 0.48);
    let right_phase = segment_bell(u, 0.48, 1.0);
    let look = left_phase * 0.48 - right_phase * 0.44;
    let env = bell(u);

    s.body.rotation = Quat::from_euler(EulerRot::YXZ, look * 0.24, 0.03 * env, -look * 0.07);
    s.head.rotation = Quat::from_euler(EulerRot::YXZ, look * 0.85, -0.04 * env, look * 0.16);
    s.right_arm.rotation = Quat::from_euler(EulerRot::YXZ, 0.0, -0.06 - look * 0.12, -0.09);
    s.left_arm.rotation = Quat::from_euler(EulerRot::YXZ, 0.0, 0.06 + look * 0.12, 0.09);
    // 右脚随张望轻微外展换重心
    s.right_leg.rotation = Quat::from_euler(EulerRot::YXZ, -0.18 * left_phase, 0.02, -0.06 * env);
    s.left_leg.rotation = Quat::from_euler(EulerRot::YXZ, 0.14 * right_phase, -0.02, 0.04 * env);
    s.cape.rotation = Quat::from_euler(EulerRot::YXZ, 0.0, 0.18 + 0.06 * env, -look * 0.08);
    s
}

/// 2. 侧倾端详右手（源自 Axolotl `idle_sub_3`：上半身柔和侧倾 + 抬手端详）。
fn eval_lean_and_inspect(u: f32, mut s: SkeletonState) -> SkeletonState {
    let env = bell(u).powf(0.75);
    let gentle_bob = (u * TAU * 1.5).sin() * 0.06 * env;
    let late_arm = segment_bell(u, 0.48, 0.96);

    s.body.rotation = Quat::from_euler(EulerRot::YXZ, 0.14 * env, 0.06 * env, -0.18 * env);
    s.body.translation.y = -0.22 * PX * env;

    s.head.rotation = Quat::from_euler(
        EulerRot::YXZ,
        -0.22 * env + 0.18 * late_arm,
        0.18 * env + gentle_bob * 0.5,
        -0.14 * env,
    );

    // 右臂向前上方斜抬至身前微摆
    s.right_arm.rotation = Quat::from_euler(
        EulerRot::YXZ,
        -0.24 * env,
        -0.84 * env + gentle_bob,
        0.34 * env,
    );
    // 左臂先保持平衡，后段轻抬呼应
    s.left_arm.rotation = Quat::from_euler(
        EulerRot::YXZ,
        0.12 * late_arm,
        -0.26 * late_arm + 0.08 * env,
        0.16 * env,
    );
    s.left_leg.rotation = Quat::from_euler(EulerRot::YXZ, 0.12 * env, -0.05 * env, 0.05 * env);
    s.cape.rotation = Quat::from_euler(EulerRot::YXZ, 0.0, 0.24 * env + 0.14, 0.08 * env);
    s
}

/// 3. 叉腰轻晃（源自 Axolotl `idle_sub_1`：双臂微张后拉叉腰 + 自信两拍律动）。
fn eval_hands_on_hips(u: f32, mut s: SkeletonState) -> SkeletonState {
    let env = plateau(u, 0.16, 0.84);
    let sway_beat = (u * TAU * 2.0).sin() * env;
    let head_turn = (u * TAU).sin() * env;

    // 躯干自信轻挺并随两拍柔和前后/左右律动
    s.body.rotation = Quat::from_euler(
        EulerRot::YXZ,
        head_turn * 0.06,
        -0.06 * env + sway_beat * 0.055,
        sway_beat * 0.045,
    );
    s.body.translation.y = (0.14 + 0.10 * sway_beat.abs()) * PX * env;

    s.head.rotation = Quat::from_euler(
        EulerRot::YXZ,
        head_turn * 0.18,
        0.04 * sway_beat,
        -head_turn * 0.10,
    );

    // 双臂向外展并略微后收形成 Minecraft 方块风叉腰姿态（不穿模躯干）
    let arm_pitch = 0.24 * env + sway_beat * 0.08;
    let arm_out = 0.42 * env;
    s.right_arm.rotation = Quat::from_euler(EulerRot::YXZ, -0.20 * env, arm_pitch, -arm_out);
    s.left_arm.rotation = Quat::from_euler(EulerRot::YXZ, 0.20 * env, arm_pitch, arm_out);

    // 腿部反向轻抵保持稳健站姿
    s.right_leg.rotation =
        Quat::from_euler(EulerRot::YXZ, -0.06 * env, -0.05 * sway_beat, -0.05 * env);
    s.left_leg.rotation =
        Quat::from_euler(EulerRot::YXZ, 0.06 * env, -0.05 * sway_beat, 0.05 * env);
    s.cape.rotation = Quat::from_euler(EulerRot::YXZ, 0.0, 0.20 + 0.08 * sway_beat.abs(), 0.0);
    s
}

/// 4. 挥手打招呼（右臂高举轻快挥动 + 友好歪头微笑感）。
fn eval_friendly_wave(u: f32, mut s: SkeletonState) -> SkeletonState {
    let env = plateau(u, 0.18, 0.80);
    let wave = (u * TAU * 2.6).sin() * env;

    s.body.rotation = Quat::from_euler(EulerRot::YXZ, 0.10 * env, -0.03 * env, -0.10 * env);
    s.body.translation.y = 0.18 * PX * env;

    s.head.rotation = Quat::from_euler(
        EulerRot::YXZ,
        -0.08 * env,
        -0.06 * env + 0.04 * wave,
        0.14 * env,
    );

    // 右臂向前上方高举约 145°（rx ≈ -2.45 rad），并通过 rz 摆动挥手
    s.right_arm.rotation = Quat::from_euler(
        EulerRot::YXZ,
        -0.12 * env,
        -2.42 * env,
        -0.28 * env + wave * 0.32,
    );
    // 左臂自然垂落微张平衡
    s.left_arm.rotation = Quat::from_euler(EulerRot::YXZ, 0.0, 0.08 * env, 0.18 * env);
    s.cape.rotation = Quat::from_euler(EulerRot::YXZ, 0.0, 0.26 * env + 0.14, 0.06 * env);
    s
}

/// 5. 伸懒腰舒展（深呼吸抬胸 + 双臂高举展开 + 披风扬起）。
fn eval_relaxed_stretch(u: f32, mut s: SkeletonState) -> SkeletonState {
    let env = smoothstep(bell(u));
    let stretch_peak = (u * PI).sin().powf(1.4);

    s.body.rotation = Quat::from_euler(EulerRot::YXZ, 0.0, -0.10 * env, 0.0);
    s.body.translation.y = 0.34 * PX * env;

    s.head.rotation = Quat::from_euler(EulerRot::YXZ, 0.0, -0.18 * env, 0.07 * env);

    // 双臂高举成 V 字舒展姿态
    let arm_lift = -1.65 * stretch_peak;
    let arm_spread = 0.52 * env;
    s.right_arm.rotation = Quat::from_euler(EulerRot::YXZ, 0.0, arm_lift, -arm_spread);
    s.left_arm.rotation = Quat::from_euler(EulerRot::YXZ, 0.0, arm_lift, arm_spread);
    s.cape.rotation = Quat::from_euler(EulerRot::YXZ, 0.0, 0.36 * env + 0.14, 0.0);
    s
}

/// 6. 轻点脚尖等待（重心移至左腿 + 右脚三拍轻快点地）。
fn eval_foot_tap(u: f32, mut s: SkeletonState) -> SkeletonState {
    let env = plateau(u, 0.14, 0.86);
    // 三次清脆的点脚节拍
    let tap = ((u * PI * 3.0).sin().abs()).powf(1.5) * env;

    s.body.rotation = Quat::from_euler(EulerRot::YXZ, -0.06 * env, 0.03 * env, -0.08 * env);
    s.body.translation.x = 0.22 * PX * env;
    s.body.translation.y = -0.10 * PX * env + 0.08 * PX * tap;

    s.head.rotation = Quat::from_euler(EulerRot::YXZ, 0.08 * env, 0.05 * tap, 0.10 * env);

    s.right_arm.rotation = Quat::from_euler(EulerRot::YXZ, 0.0, 0.08 * env, -0.18 * env);
    s.left_arm.rotation = Quat::from_euler(EulerRot::YXZ, 0.0, -0.04 * env, 0.14 * env);

    // 右腿略前伸并随节拍轻抬轻落
    s.right_leg.rotation = Quat::from_euler(
        EulerRot::YXZ,
        -0.12 * env,
        -0.14 * env - 0.18 * tap,
        -0.06 * env,
    );
    s.right_leg.translation.y = 0.32 * PX * tap;
    s.left_leg.rotation = Quat::from_euler(EulerRot::YXZ, 0.06 * env, 0.03 * env, 0.02 * env);
    s.cape.rotation = Quat::from_euler(EulerRot::YXZ, 0.0, 0.18 + 0.05 * tap, 0.04 * env);
    s
}

/// 7. 好奇歪头（俏皮双拍歪头 + 微微耸肩）。
fn eval_curious_head_tilt(u: f32, mut s: SkeletonState) -> SkeletonState {
    let first = segment_bell(u, 0.0, 0.56);
    let second = segment_bell(u, 0.52, 1.0);
    let tilt = first * 0.34 - second * 0.24;
    let shrug = (first + second).min(1.0);

    s.body.rotation = Quat::from_euler(EulerRot::YXZ, -tilt * 0.18, 0.04 * shrug, tilt * 0.14);
    s.head.rotation = Quat::from_euler(
        EulerRot::YXZ,
        tilt * 0.28,
        -0.08 * first + 0.05 * second,
        tilt,
    );

    // 配合歪头轻微耸肩微张双臂
    s.right_arm.translation.y = 0.22 * PX * shrug;
    s.left_arm.translation.y = 0.22 * PX * shrug;
    s.right_arm.rotation =
        Quat::from_euler(EulerRot::YXZ, 0.0, -0.06 * shrug, -0.16 * shrug - 0.06);
    s.left_arm.rotation = Quat::from_euler(EulerRot::YXZ, 0.0, -0.06 * shrug, 0.16 * shrug + 0.06);
    s.cape.rotation = Quat::from_euler(EulerRot::YXZ, 0.0, 0.18 + 0.06 * shrug, -tilt * 0.10);
    s
}

/// 8. 换姿抱胸（微转三七身 + 换步重心 + 右臂自然轻抱身前）。
fn eval_heroic_shift(u: f32, mut s: SkeletonState) -> SkeletonState {
    let env = plateau(u, 0.18, 0.82);
    let breathe = (u * TAU).sin() * 0.03 * env;

    s.body.rotation = Quat::from_euler(
        EulerRot::YXZ,
        0.22 * env,
        -0.04 * env + breathe,
        -0.06 * env,
    );
    s.body.translation.y = 0.12 * PX * env;

    // 头部回望镜头，带出自信三七侧身感
    s.head.rotation = Quat::from_euler(EulerRot::YXZ, -0.24 * env, 0.04 * env, 0.06 * env);

    // 右臂向前抬起并轻横于身前（rx < -0.6 确保在躯干正前方不穿模）
    s.right_arm.rotation = Quat::from_euler(
        EulerRot::YXZ,
        -0.28 * env,
        -0.68 * env + breathe,
        0.34 * env,
    );
    // 左臂自然微后摆平衡
    s.left_arm.rotation = Quat::from_euler(EulerRot::YXZ, 0.10 * env, 0.18 * env, 0.14 * env);

    // 右脚轻迈半步，左脚微后撤
    s.right_leg.rotation = Quat::from_euler(EulerRot::YXZ, -0.08 * env, -0.14 * env, -0.04 * env);
    s.left_leg.rotation = Quat::from_euler(EulerRot::YXZ, 0.10 * env, 0.12 * env, 0.04 * env);
    s.cape.rotation = Quat::from_euler(EulerRot::YXZ, 0.0, 0.28 * env + 0.14, -0.08 * env);
    s
}

/// 点击互动反馈（源自 Axolotl `interact`：轻快微跳 + 躯干后仰回弹 + 双臂外展 + 披风扬起）。
pub(super) fn eval_interact(u: f32, mut s: SkeletonState) -> SkeletonState {
    // 前 45% 快速跃起，后 55% 柔和回落带轻微阻尼反弹
    let hop = if u < 0.45 {
        (smoothstep(u / 0.45) * PI).sin()
    } else {
        let r = (u - 0.45) / 0.55;
        -(r * PI).sin() * 0.18 * (1.0 - r)
    };
    let recoil = (u * TAU * 1.15).sin() * (1.0 - u);

    let lift_y = 0.46 * PX * hop;
    s.body.translation.y += lift_y;
    s.body.rotation = Quat::from_euler(EulerRot::YXZ, 0.0, -0.08 * hop + 0.05 * recoil, 0.0);

    s.head.rotation = Quat::from_euler(
        EulerRot::YXZ,
        0.0,
        -0.11 * hop + 0.06 * recoil,
        0.04 * recoil,
    );

    // 双臂轻惊外展上扬后回落
    let arm_flare = 0.20 * hop.max(0.0);
    s.right_arm.rotation = Quat::from_euler(
        EulerRot::YXZ,
        0.0,
        -0.18 * hop + 0.08 * recoil,
        -0.08 - arm_flare,
    );
    s.left_arm.rotation = Quat::from_euler(
        EulerRot::YXZ,
        0.0,
        -0.18 * hop + 0.08 * recoil,
        0.08 + arm_flare,
    );

    // 双腿同步离地微抬，避免与躯干脱节
    s.right_leg.translation.y += lift_y * 0.85;
    s.left_leg.translation.y += lift_y * 0.85;
    s.right_leg.rotation = Quat::from_euler(EulerRot::YXZ, 0.0, 0.06 * hop, -0.02 * hop.max(0.0));
    s.left_leg.rotation = Quat::from_euler(EulerRot::YXZ, 0.0, -0.08 * hop, 0.02 * hop.max(0.0));

    // 披风随跃起明显扬起
    s.cape.rotation = Quat::from_euler(EulerRot::YXZ, 0.0, 0.20 + 0.28 * hop.max(0.0), 0.0);
    s
}

#[inline]
pub(super) fn smoothstep(x: f32) -> f32 {
    let t = x.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// `[0, 1]` 上的单峰平滑钟形包络（两端为 0，中点为 1）。
#[inline]
fn bell(u: f32) -> f32 {
    (u.clamp(0.0, 1.0) * PI).sin()
}

/// 区间 `[start, end]` 上的局部平滑钟形包络。
#[inline]
fn segment_bell(u: f32, start: f32, end: f32) -> f32 {
    if u <= start || u >= end || end <= start {
        return 0.0;
    }
    (smoothstep((u - start) / (end - start)) * PI).sin()
}

/// 带平台保持段的平滑梯形包络（`0 -> rise` 淡入，`rise -> fall` 保持 1，`fall -> 1` 淡出）。
#[inline]
fn plateau(u: f32, rise: f32, fall: f32) -> f32 {
    if u < rise {
        smoothstep(u / rise.max(1e-4))
    } else if u > fall {
        smoothstep((1.0 - u) / (1.0 - fall).max(1e-4))
    } else {
        1.0
    }
}

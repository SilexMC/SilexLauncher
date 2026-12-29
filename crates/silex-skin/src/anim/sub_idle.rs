//! 内置 8 套随机待机小动作定义与姿态求值。

use std::f32::consts::{PI, TAU};

use glam::{EulerRot, Quat};

use super::state::{PX, SkeletonState, bell, plateau, segment_bell, smoothstep};

/// 内置随机待机小动作类型。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum IdleAnimation {
    /// 环顾四周（参考 Axolotl `idle_sub_2`：左右张望 + 轻换重心）。
    LookAround,
    /// 侧倾端详右手（参考 Axolotl `idle_sub_3`：上半身侧倾 + 右臂斜抬查看）。
    LeanAndInspect,
    /// 叉腰轻晃（参考 Axolotl `idle_sub_1`：双臂叉腰 + 自信前后律动与歪头）。
    HandsOnHips,
    /// 挥手打招呼（右臂高举轻挥 + 身体反向微倾平衡 + 友好点头）。
    FriendlyWave,
    /// 伸懒腰舒展（深呼吸抬胸 + 双臂高展 + 披风微扬）。
    RelaxedStretch,
    /// 轻点脚尖等待（重心左移 + 右脚轻快三拍点地 + 头部轻点节拍）。
    FootTap,
    /// 好奇歪头（俏皮双拍左右歪头 + 微微耸肩）。
    CuriousHeadTilt,
    /// 换姿抱胸（微转三七身 + 换步重心 + 右臂自然轻抱胸前）。
    HeroicShift,
}

impl IdleAnimation {
    /// 全部内置待机小动作列表。
    pub(super) const ALL: [Self; 8] = [
        Self::LookAround,
        Self::LeanAndInspect,
        Self::HandsOnHips,
        Self::FriendlyWave,
        Self::RelaxedStretch,
        Self::FootTap,
        Self::CuriousHeadTilt,
        Self::HeroicShift,
    ];

    /// 当前待机小动作的完整播放时长（秒）。
    #[must_use]
    pub(super) const fn duration(self) -> f32 {
        match self {
            Self::LookAround | Self::LeanAndInspect | Self::HeroicShift => 3.2,
            Self::HandsOnHips => 3.1,
            Self::FriendlyWave => 2.8,
            Self::RelaxedStretch | Self::FootTap => 3.0,
            Self::CuriousHeadTilt => 2.6,
        }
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

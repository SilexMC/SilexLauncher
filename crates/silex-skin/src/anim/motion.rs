//! 基础待机呼吸与点击互动轻跳姿态求值。

use std::f32::consts::{PI, TAU};

use glam::{EulerRot, Quat};

use super::state::{BoneTransform, PX, SkeletonState, smoothstep};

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

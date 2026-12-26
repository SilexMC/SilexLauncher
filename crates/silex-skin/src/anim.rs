//! 骨骼层级：
//! - `Body`（枢轴位于腰髋部）驱动整个上半身倾斜、呼吸与重心微移；
//! - `Head`、`RightArm`、`LeftArm`、`Cape` 自动继承 `Body` 的世界变换，动作连贯自然；
//! - 基础 `idle` 持续循环，每隔约 `6.5s` 自动通过 `0.3s` `Quat::slerp` 平滑切入随机小动作并回归。

use std::f32::consts::{PI, TAU};

use glam::{EulerRot, Mat4, Quat, Vec3};

use crate::model::Pose;

const PX: f32 = 1.0 / 16.0;
/// 两次随机小动作之间的基础间隔（秒）。
const SUB_IDLE_INTERVAL_SECS: f32 = 6.5;
/// 动作切换时的交叉淡入淡出时长（秒）。
const CROSSFADE_SECS: f32 = 0.30;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SubIdleKind {
    /// 生动环顾四周（腰部微转 + 头部左右张望歪头）。
    LookAround,
    /// 经典侧倾看手/摆姿（上半身从腰部自然侧倾 + 右臂斜抬 + 歪头）。
    LeanAndInspect,
    /// 轻盈舒展双臂与肩背（伴随披风微扬）。
    RelaxedStretch,
}

impl SubIdleKind {
    const ALL: [Self; 3] = [Self::LookAround, Self::LeanAndInspect, Self::RelaxedStretch];

    fn duration(self) -> f32 {
        match self {
            Self::LookAround => 2.8,
            Self::LeanAndInspect => 3.0,
            Self::RelaxedStretch => 2.6,
        }
    }
}

/// 单个骨骼的平滑插值姿态（平移 + 旋转四元数）。
#[derive(Debug, Clone, Copy)]
struct BoneTransform {
    translation: Vec3,
    rotation: Quat,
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

    fn blend(self, other: Self, weight: f32) -> Self {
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
struct SkeletonState {
    head: BoneTransform,
    body: BoneTransform,
    right_arm: BoneTransform,
    left_arm: BoneTransform,
    right_leg: BoneTransform,
    left_leg: BoneTransform,
    cape: BoneTransform,
}

impl SkeletonState {
    fn blend(self, other: Self, weight: f32) -> Self {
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

    fn to_pose(self) -> Pose {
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

/// 待机与随机小动作骨骼动画播放器。
#[derive(Debug, Clone)]
pub struct AnimPlayer {
    elapsed: f32,
    next_sub_trigger: f32,
    active_sub: Option<(SubIdleKind, f32)>,
    last_sub: Option<SubIdleKind>,
    rng_state: u64,
}

impl Default for AnimPlayer {
    fn default() -> Self {
        Self::new(0x51A3_7C0D_9E37_79B9)
    }
}

impl AnimPlayer {
    /// 创建带确定性种子的动画播放器。
    #[must_use]
    pub fn new(seed: u64) -> Self {
        Self {
            elapsed: 0.0,
            // 首次打开衣柜约 2.8 秒后即可看到第一个灵动小动作
            next_sub_trigger: 2.8,
            active_sub: None,
            last_sub: None,
            rng_state: if seed == 0 {
                0x9E37_79B9_7F4A_7C15
            } else {
                seed
            },
        }
    }

    /// 推进动画时钟 `dt` 秒并返回当前混合后的层级骨骼姿态。
    pub fn advance(&mut self, dt: f32) -> Pose {
        let clamped_dt = dt.clamp(0.0, 0.1);
        self.elapsed += clamped_dt;

        if let Some((kind, sub_t)) = self.active_sub {
            let next_t = sub_t + clamped_dt;
            if next_t >= kind.duration() {
                self.active_sub = None;
                let jitter = (self.next_unit_f32() - 0.5) * 2.2;
                self.next_sub_trigger = self.elapsed + SUB_IDLE_INTERVAL_SECS + jitter;
            } else {
                self.active_sub = Some((kind, next_t));
            }
        } else if self.elapsed >= self.next_sub_trigger {
            let kind = self.pick_next_sub_idle();
            self.last_sub = Some(kind);
            self.active_sub = Some((kind, 0.0));
        }

        let base = eval_base_idle(self.elapsed);
        let blended = if let Some((kind, sub_t)) = self.active_sub {
            let dur = kind.duration();
            let fade_in = (sub_t / CROSSFADE_SECS).clamp(0.0, 1.0);
            let fade_out = ((dur - sub_t) / CROSSFADE_SECS).clamp(0.0, 1.0);
            let weight = smoothstep(fade_in.min(fade_out));
            let sub_pose = eval_sub_idle(kind, sub_t / dur, base);
            base.blend(sub_pose, weight)
        } else {
            base
        };

        blended.to_pose()
    }

    /// 复位动画状态到初始待机相位。
    pub fn reset(&mut self) {
        self.elapsed = 0.0;
        self.active_sub = None;
        self.next_sub_trigger = 2.8;
    }

    fn pick_next_sub_idle(&mut self) -> SubIdleKind {
        let idx = (self.next_u64() as usize) % SubIdleKind::ALL.len();
        let candidate = SubIdleKind::ALL[idx];
        if Some(candidate) == self.last_sub {
            SubIdleKind::ALL[(idx + 1) % SubIdleKind::ALL.len()]
        } else {
            candidate
        }
    }

    fn next_u64(&mut self) -> u64 {
        let mut x = self.rng_state;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.rng_state = x;
        x
    }

    fn next_unit_f32(&mut self) -> f32 {
        ((self.next_u64() >> 40) as f32) / ((1_u64 << 24) as f32)
    }
}

/// 计算基础 `idle` 呼吸与自然重心微动（上半身带动头、手、披风联动）。
fn eval_base_idle(t: f32) -> SkeletonState {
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
        -0.03 + breath * 0.025,
        -sway * 0.035 + 0.02,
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

/// 计算一次性随机小动作姿态（`u` 为 `[0.0, 1.0]` 归一化进度）。
fn eval_sub_idle(kind: SubIdleKind, u: f32, base: SkeletonState) -> SkeletonState {
    let mut s = base;
    match kind {
        SubIdleKind::LookAround => {
            let left_phase = if u < 0.46 {
                (smoothstep((u / 0.46).clamp(0.0, 1.0)) * PI).sin()
            } else {
                0.0
            };
            let right_phase = if u > 0.50 {
                (smoothstep(((u - 0.50) / 0.50).clamp(0.0, 1.0)) * PI).sin()
            } else {
                0.0
            };
            let look = left_phase * 0.48 - right_phase * 0.42;

            s.body.rotation = Quat::from_euler(EulerRot::YXZ, look * 0.25, 0.03, -look * 0.08);
            s.head.rotation = Quat::from_euler(EulerRot::YXZ, look * 0.82, -0.05, look * 0.18);
            s.right_arm.rotation = Quat::from_euler(EulerRot::YXZ, 0.0, -0.08 - look * 0.12, -0.09);
            s.left_arm.rotation = Quat::from_euler(EulerRot::YXZ, 0.0, 0.08 + look * 0.12, 0.09);
        }
        SubIdleKind::LeanAndInspect => {
            // 上半身从腰部柔和侧倾，右臂斜抬至身前微摆，头部微歪注视
            let env = (u * PI).sin().powf(0.7);
            let gentle_bob = (u * TAU * 1.5).sin() * 0.06 * env;

            s.body.rotation = Quat::from_euler(EulerRot::YXZ, 0.14 * env, 0.07 * env, -0.20 * env);
            s.body.translation.y = -0.25 * PX * env;

            s.head.rotation = Quat::from_euler(
                EulerRot::YXZ,
                -0.18 * env,
                0.12 * env + gentle_bob * 0.5,
                -0.12 * env,
            );

            // 右臂斜向身前抬起（类似图三动作）
            s.right_arm.rotation = Quat::from_euler(
                EulerRot::YXZ,
                -0.25 * env,
                -0.82 * env + gentle_bob,
                0.38 * env,
            );
            // 左臂自然垂落微张保持平衡
            s.left_arm.rotation = Quat::from_euler(EulerRot::YXZ, 0.0, 0.10 * env, 0.18 * env);
            s.cape.rotation = Quat::from_euler(EulerRot::YXZ, 0.0, 0.24 * env + 0.14, 0.08 * env);
        }
        SubIdleKind::RelaxedStretch => {
            let env = smoothstep((u * PI).sin().clamp(0.0, 1.0));
            s.body.rotation = Quat::from_euler(EulerRot::YXZ, 0.0, -0.08 * env, 0.0);
            s.body.translation.y = 0.28 * PX * env;
            s.head.rotation = Quat::from_euler(EulerRot::YXZ, 0.0, -0.14 * env, 0.06 * env);
            s.right_arm.rotation = Quat::from_euler(EulerRot::YXZ, 0.0, -0.45 * env, -0.46 * env);
            s.left_arm.rotation = Quat::from_euler(EulerRot::YXZ, 0.0, -0.45 * env, 0.46 * env);
            s.cape.rotation = Quat::from_euler(EulerRot::YXZ, 0.0, 0.32 * env + 0.14, 0.0);
        }
    }
    s
}

#[inline]
fn smoothstep(x: f32) -> f32 {
    let t = x.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

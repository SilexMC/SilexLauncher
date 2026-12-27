//! 骨骼动画播放器与调度状态机。
//!
//! 骨骼层级：
//! - `Body`（枢轴位于腰髋部）驱动整个上半身倾斜、呼吸与重心微移；
//! - `Head`、`RightArm`、`LeftArm`、`Cape` 自动继承 `Body` 的世界变换，动作连贯自然；
//! - 基础 `idle` 持续循环，每隔约 `5.5s` 自动通过 `0.32s` `Quat::slerp` 平滑切入随机待机小动作并回归；
//! - 支持点击角色触发即时轻跳互动反馈（`trigger_interact`）。

mod poses;

use crate::model::Pose;

use self::poses::{eval_base_idle, eval_interact, eval_sub_idle, smoothstep};

/// 两次随机小动作之间的基础间隔（秒）。
const SUB_IDLE_INTERVAL_SECS: f32 = 5.5;
/// 随机待机动作切换时的交叉淡入淡出时长（秒）。
const CROSSFADE_SECS: f32 = 0.32;
/// 点击互动反馈动作时长（秒）。
const INTERACT_DURATION_SECS: f32 = 0.56;
/// 点击互动快速起手淡入时长（秒）。
const INTERACT_FADE_IN_SECS: f32 = 0.09;
/// 点击互动柔和回落淡出时长（秒）。
const INTERACT_FADE_OUT_SECS: f32 = 0.20;
/// 两次点击互动之间的防鬼畜冷却时间（秒）。
const INTERACT_COOLDOWN_SECS: f32 = 0.14;

/// 内置随机待机小动作类型。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IdleAnimation {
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
    pub const ALL: [Self; 8] = [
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
    pub const fn duration(self) -> f32 {
        match self {
            Self::LookAround => 3.2,
            Self::LeanAndInspect => 3.2,
            Self::HandsOnHips => 3.1,
            Self::FriendlyWave => 2.8,
            Self::RelaxedStretch => 3.0,
            Self::FootTap => 3.0,
            Self::CuriousHeadTilt => 2.6,
            Self::HeroicShift => 3.2,
        }
    }
}

/// 待机、随机小动作与点击互动骨骼动画播放器。
#[derive(Debug, Clone)]
pub struct AnimPlayer {
    elapsed: f32,
    next_sub_trigger: f32,
    active_sub: Option<(IdleAnimation, f32)>,
    active_interact: Option<f32>,
    interact_cooldown_until: f32,
    shuffle_bag: [IdleAnimation; IdleAnimation::ALL.len()],
    bag_cursor: usize,
    last_sub: Option<IdleAnimation>,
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
        let mut player = Self {
            elapsed: 0.0,
            // 首次打开衣柜约 2.4 秒后即可看到第一个灵动小动作
            next_sub_trigger: 2.4,
            active_sub: None,
            active_interact: None,
            interact_cooldown_until: 0.0,
            shuffle_bag: IdleAnimation::ALL,
            bag_cursor: IdleAnimation::ALL.len(),
            last_sub: None,
            rng_state: if seed == 0 {
                0x9E37_79B9_7F4A_7C15
            } else {
                seed
            },
        };
        player.refill_shuffle_bag();
        player
    }

    /// 主动触发指定待机小动作（可用于预览或测试）。
    pub fn play_sub_idle(&mut self, kind: IdleAnimation) {
        self.last_sub = Some(kind);
        self.active_sub = Some((kind, 0.0));
    }

    /// 触发一次点击互动轻跳反馈（参考 Axolotl `interact`）。
    ///
    /// 若当前互动动作仍在播放或处于短暂冷却期内则忽略本次请求（返回 `false`），
    /// 彻底避免快速连点导致角色瞬移抽搐。
    pub fn trigger_interact(&mut self) -> bool {
        if self.active_interact.is_some() || self.elapsed < self.interact_cooldown_until {
            return false;
        }
        self.active_interact = Some(0.0);
        true
    }

    /// 当前正在播放的随机待机小动作（若处于基础呼吸待机则返回 `None`）。
    #[must_use]
    pub const fn active_sub_idle(&self) -> Option<IdleAnimation> {
        match self.active_sub {
            Some((kind, _)) => Some(kind),
            None => None,
        }
    }

    /// 推进动画时钟 `dt` 秒并返回当前混合后的层级骨骼姿态。
    pub fn advance(&mut self, dt: f32) -> Pose {
        let clamped_dt = dt.clamp(0.0, 0.1);
        self.elapsed += clamped_dt;

        // 1. 推进点击互动覆盖层
        if let Some(t) = self.active_interact {
            let next_t = t + clamped_dt;
            if next_t >= INTERACT_DURATION_SECS {
                self.active_interact = None;
                self.interact_cooldown_until = self.elapsed + INTERACT_COOLDOWN_SECS;
            } else {
                self.active_interact = Some(next_t);
            }
        }

        // 2. 推进随机待机小动作调度
        if let Some((kind, sub_t)) = self.active_sub {
            let next_t = sub_t + clamped_dt;
            if next_t >= kind.duration() {
                self.active_sub = None;
                let jitter = (self.next_unit_f32() - 0.5) * 2.4;
                self.next_sub_trigger = self.elapsed + SUB_IDLE_INTERVAL_SECS + jitter;
            } else {
                self.active_sub = Some((kind, next_t));
            }
        } else if self.active_interact.is_none() && self.elapsed >= self.next_sub_trigger {
            let kind = self.pick_next_sub_idle();
            self.last_sub = Some(kind);
            self.active_sub = Some((kind, 0.0));
        }

        // 3. 混合基础待机 -> 随机小动作 -> 点击互动反馈
        let base = eval_base_idle(self.elapsed);
        let with_sub = if let Some((kind, sub_t)) = self.active_sub {
            let dur = kind.duration();
            let fade_in = (sub_t / CROSSFADE_SECS).clamp(0.0, 1.0);
            let fade_out = ((dur - sub_t) / CROSSFADE_SECS).clamp(0.0, 1.0);
            let weight = smoothstep(fade_in.min(fade_out));
            let sub_pose = eval_sub_idle(kind, (sub_t / dur).clamp(0.0, 1.0), base);
            base.blend(sub_pose, weight)
        } else {
            base
        };

        let final_state = if let Some(interact_t) = self.active_interact {
            let fade_in = (interact_t / INTERACT_FADE_IN_SECS).clamp(0.0, 1.0);
            let fade_out =
                ((INTERACT_DURATION_SECS - interact_t) / INTERACT_FADE_OUT_SECS).clamp(0.0, 1.0);
            let weight = smoothstep(fade_in.min(fade_out));
            let interact_pose = eval_interact(
                (interact_t / INTERACT_DURATION_SECS).clamp(0.0, 1.0),
                with_sub,
            );
            with_sub.blend(interact_pose, weight)
        } else {
            with_sub
        };

        final_state.to_pose()
    }

    /// 复位动画状态到初始待机相位。
    pub fn reset(&mut self) {
        self.elapsed = 0.0;
        self.active_sub = None;
        self.active_interact = None;
        self.interact_cooldown_until = 0.0;
        self.next_sub_trigger = 2.4;
    }

    fn pick_next_sub_idle(&mut self) -> IdleAnimation {
        if self.bag_cursor >= self.shuffle_bag.len() {
            self.refill_shuffle_bag();
        }
        let kind = self.shuffle_bag[self.bag_cursor];
        self.bag_cursor += 1;
        kind
    }

    /// Fisher-Yates 洗牌袋：保证所有待机动作轮流展示且首尾衔接不连播同一动作。
    fn refill_shuffle_bag(&mut self) {
        self.shuffle_bag = IdleAnimation::ALL;
        let len = self.shuffle_bag.len();
        for i in (1..len).rev() {
            let j = (self.next_u64() as usize) % (i + 1);
            self.shuffle_bag.swap(i, j);
        }
        if let Some(last) = self.last_sub
            && self.shuffle_bag[0] == last
        {
            self.shuffle_bag.swap(0, len - 1);
        }
        self.bag_cursor = 0;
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

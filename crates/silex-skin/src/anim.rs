//! 骨骼动画播放器与调度状态机。
//!
//! 骨骼层级：
//! - `Body`（枢轴位于腰髋部）驱动整个上半身倾斜、呼吸与重心微移；
//! - `Head`、`RightArm`、`LeftArm`、`Cape` 自动继承 `Body` 的世界变换，动作连贯自然；
//! - 基础 `idle` 持续循环，每隔约 `5.5s` 自动通过 `0.32s` `Quat::slerp` 平滑切入随机待机小动作并回归；
//! - 支持点击角色触发即时轻跳互动反馈（`trigger_interact`）。

mod motion;
mod player;
mod state;
mod sub_idle;

pub use player::AnimPlayer;

#[cfg(test)]
#[path = "../tests/unit/anim.rs"]
mod tests;

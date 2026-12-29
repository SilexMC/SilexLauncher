//! Minecraft 玩家 3D 模型几何与骨骼定义（Classic 4px / Slim 3px / 披风）。
//!
//! 坐标系约定（右手系）：
//! - `+Y` 向上，角色总高 `32px = 2.0` 世界单位（脚底 `y = -1.0`，头顶 `y = +1.0`）。
//! - `+Z` 朝向正前方（屏幕外侧观察者方向）。
//! - `-X` 为角色右侧（正面观察时的屏幕左侧），`+X` 为角色左侧（正面观察时的屏幕右侧）。
//!
//! 内部模块依赖严格单向：`types <- geometry <- voxel <- player`。

mod geometry;
mod player;
mod types;
mod voxel;

pub use player::PlayerModel;
pub(crate) use types::{BoneId, Triangle};
pub use types::{Pose, SkinVariant};

#[cfg(test)]
#[path = "../tests/unit/model.rs"]
mod tests;

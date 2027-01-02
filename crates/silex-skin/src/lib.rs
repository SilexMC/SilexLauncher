//! SilexLauncher 纯 Rust CPU 软光栅化 Minecraft 3D 皮肤渲染引擎。
//!
//! 特点：
//! - 零 `unsafe`、零 GPUI 依赖、零异步运行时依赖；
//! - 支持 Classic（4px）/ Slim（3px）模型、披风、`64×64` 与旧版 `64×32` 皮肤兼容；
//! - `64×64` 皮肤自动启用 3D 外层立体体素化（含邻接面剔除），高清皮肤自动回退薄壳；
//! - 支持双 Pass 半透明混合、像素风最近邻采样、Z-Buffer、Flat 光照与 2× SSAA；
//! - 内置待机呼吸与随机小动作平滑骨骼动画播放器（`AnimPlayer`）。

#![forbid(unsafe_code)]

mod anim;
mod error;
mod model;
mod raster;
mod snapshot;
mod texture;

pub use anim::AnimPlayer;
pub use error::SkinError;
pub use model::{PlayerModel, Pose};
pub use raster::{
    ArmorOverlay, ArmorSlotRender, FrameBuffer, RenderConfig, Renderer, SkinScene, SpotlightConfig,
};
pub use snapshot::{
    SNAPSHOT_RENDERER_VERSION, SnapshotConfig, render_skin_snapshot_webp,
    render_skin_snapshot_webp_with_armor,
};
pub use texture::{
    ArmorComposeInput, ArmorSlot, ArmorTexture, CapeTexture, DEFAULT_LEATHER_COLOR, SkinTexture,
    SkinVariant, compose_armor_texture, compose_tinted_icon_png, upscale_pixel_icon_png,
};

#[cfg(test)]
#[path = "../tests/unit/fixtures.rs"]
mod test_fixtures;

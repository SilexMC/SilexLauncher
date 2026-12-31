//! 纯 Rust CPU 软光栅化管线（Z-Buffer + 最近邻采样 + Flat 光照 + 4× RGSS MSAA）。

mod backdrop;
mod camera;
mod framebuffer;
mod pipeline;
mod resolve;
mod scanline;
mod triangle;

pub use self::backdrop::SpotlightConfig;
pub use self::camera::RenderConfig;
pub use self::framebuffer::FrameBuffer;
pub use self::pipeline::{ArmorOverlay, ArmorSlotRender, Renderer, SkinScene};

#[cfg(test)]
#[path = "../tests/unit/raster.rs"]
mod tests;

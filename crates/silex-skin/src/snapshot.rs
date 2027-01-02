//! 离线 3D 皮肤静态快照渲染与无损 WebP 编码。
//!
//! 专供皮肤库列表卡片复用：后台限流渲染一次并按内容哈希落盘为 `.webp`，
//! 列表滚动时直接复用磁盘静态图片，避免多实例实时 3D 渲染开销。

use std::io::Cursor;

use image::ExtendedColorType;
use image::codecs::webp::WebPEncoder;

use crate::error::SkinError;
use crate::model::{PlayerModel, Pose};
use crate::raster::{ArmorOverlay, FrameBuffer, RenderConfig, Renderer, SkinScene};
use crate::texture::{CapeTexture, SkinTexture, SkinVariant};

/// 快照渲染管线版本号。
///
/// 每次调整快照构图、姿态、光照或体素外观时递增此版本，可让上层磁盘缓存自动失效重建。
pub const SNAPSHOT_RENDERER_VERSION: &str = "v4";

/// 离线静态快照渲染配置。
#[derive(Debug, Clone, Copy)]
pub struct SnapshotConfig {
    /// 快照宽度（像素，默认 `192`）。
    pub width: u32,
    /// 快照高度（像素，默认 `256`）。
    pub height: u32,
    /// 是否启用 2× 超采样抗锯齿（默认 `true`，保证静态缩略图边缘平滑）。
    pub ssaa: bool,
    /// 水平旋转角（弧度，默认 `-0.38` 呈统一 3/4 展厅侧视角）。
    pub yaw_rad: f32,
    /// 俯仰角（弧度，默认 `0.14`）。
    pub pitch_rad: f32,
    /// 是否绘制脚底柔和接触阴影（默认 `true`）。
    pub ground_shadow: bool,
}

impl Default for SnapshotConfig {
    fn default() -> Self {
        Self {
            width: 192,
            height: 256,
            ssaa: true,
            yaw_rad: -0.38,
            pitch_rad: 0.14,
            ground_shadow: true,
        }
    }
}

impl SnapshotConfig {
    /// 转换为底层软光栅渲染参数。
    #[must_use]
    fn to_render_config(self) -> RenderConfig {
        RenderConfig {
            width: self.width,
            height: self.height,
            ssaa: self.ssaa,
            yaw_rad: self.yaw_rad,
            pitch_rad: self.pitch_rad,
            camera_distance: 4.25,
            camera_target_y: -0.02,
            ground_shadow: self.ground_shadow,
            spotlight: None,
        }
    }
}

/// 离线渲染单张 3D 皮肤静态快照并返回直通 RGBA8 像素字节（长度 `width * height * 4`）。
fn render_skin_snapshot_rgba(
    texture: &SkinTexture,
    variant: SkinVariant,
    cape: Option<&CapeTexture>,
    armor: Option<&ArmorOverlay<'_>>,
    config: &SnapshotConfig,
) -> Result<Vec<u8>, SkinError> {
    let model = PlayerModel::build_for_texture(variant, texture);
    let renderer = Renderer::new();
    let mut fb = FrameBuffer::new();
    let render_cfg = config.to_render_config();

    let pose = Pose::studio_showcase();
    renderer.render_with_cape(
        &SkinScene {
            model: &model,
            texture,
            cape,
            armor,
            pose: &pose,
            config: &render_cfg,
        },
        &mut fb,
    )?;
    Ok(fb.to_rgba_bytes())
}

/// 离线渲染单张 3D 皮肤静态快照并编码为无损 WebP 字节流（无盔甲叠加层）。
pub fn render_skin_snapshot_webp(
    texture: &SkinTexture,
    variant: SkinVariant,
    cape: Option<&CapeTexture>,
    config: &SnapshotConfig,
) -> Result<Vec<u8>, SkinError> {
    render_skin_snapshot_webp_with_armor(texture, variant, cape, None, config)
}

/// 离线渲染带可选盔甲与纹饰叠加层的 3D 皮肤静态快照，并编码为无损 WebP 字节流。
pub fn render_skin_snapshot_webp_with_armor(
    texture: &SkinTexture,
    variant: SkinVariant,
    cape: Option<&CapeTexture>,
    armor: Option<&ArmorOverlay<'_>>,
    config: &SnapshotConfig,
) -> Result<Vec<u8>, SkinError> {
    let rgba = render_skin_snapshot_rgba(texture, variant, cape, armor, config)?;
    let mut encoded = Cursor::new(Vec::new());
    let encoder = WebPEncoder::new_lossless(&mut encoded);
    encoder.encode(&rgba, config.width, config.height, ExtendedColorType::Rgba8)?;
    Ok(encoded.into_inner())
}

//! 纯 Rust CPU 软光栅化管线（Z-Buffer + 最近邻采样 + Flat 光照 + 4× RGSS MSAA）。

mod backdrop;
mod framebuffer;
mod resolve;
mod triangle;

use glam::{Mat4, Vec3};

pub use self::backdrop::SpotlightConfig;
use self::backdrop::{draw_ground_shadow, draw_stage_spotlight};
pub use self::framebuffer::FrameBuffer;
use self::framebuffer::{
    resolve_backdrop_only_into_bgra, resolve_backdrop_only_to_bgra, resolve_to_bgra,
};
use self::triangle::{LightRig, rasterize_triangle};
use crate::error::SkinError;
use crate::model::{BoneId, PlayerModel, Pose, Triangle};
use crate::texture::{CapeTexture, SkinTexture};

/// 单帧渲染参数配置。
#[derive(Debug, Clone, Copy)]
pub struct RenderConfig {
    /// 目标输出宽度（逻辑像素）。
    pub width: u32,
    /// 目标输出高度（逻辑像素）。
    pub height: u32,
    /// 是否启用 4× RGSS MSAA 边缘抗锯齿（4 旋转网格覆盖率采样 + 1× 质心像素着色）。
    pub ssaa: bool,
    /// 角色绕 Y 轴水平旋转角（弧度，`0.0` 为正对镜头）。
    pub yaw_rad: f32,
    /// 相机俯仰角（弧度，正值代表略微俯视，默认约 `0.18` ≈ 10°）。
    pub pitch_rad: f32,
    /// 相机距角色中心的基准距离（默认 `4.35`，数值越小角色在画面中占比越大）。
    pub camera_distance: f32,
    /// 相机注视目标的 Y 轴偏移（默认 `-0.02`，开启底部聚光灯舞台时可设为 `-0.08` 留出脚底光斑空间）。
    pub camera_target_y: f32,
    /// 是否绘制脚底柔和接触阴影。
    pub ground_shadow: bool,
    /// 可选舞台聚光灯效果（为 `Some` 时在角色背后与脚底绘制柔和光晕与光斑）。
    pub spotlight: Option<SpotlightConfig>,
}

impl RenderConfig {
    /// 构造默认视口渲染参数（开启 4× RGSS MSAA、轻微侧视角与脚底柔影）。
    #[must_use]
    pub fn new(width: u32, height: u32) -> Self {
        Self {
            width,
            height,
            ssaa: true,
            yaw_rad: -0.35,
            pitch_rad: 0.16,
            camera_distance: 4.35,
            camera_target_y: -0.02,
            ground_shadow: true,
            spotlight: None,
        }
    }
}

/// CPU 软光栅化渲染器（无状态、可并发调用）。
#[derive(Debug, Default, Clone, Copy)]
pub struct Renderer;

impl Renderer {
    /// 创建默认软光栅化渲染器。
    #[must_use]
    pub fn new() -> Self {
        Self
    }

    /// 将玩家模型（不含披风）按指定姿态与配置光栅化到 `fb` 中。
    pub fn render(
        &self,
        model: &PlayerModel,
        texture: &SkinTexture,
        pose: &Pose,
        config: &RenderConfig,
        fb: &mut FrameBuffer,
    ) -> Result<(), SkinError> {
        self.render_with_cape(model, texture, None, pose, config, fb)
    }

    /// 仅将舞台聚光灯与脚底阴影光栅化到 1× `fb` 中（供上层 UI 独立缓存叠加，
    /// 避免聚光灯高光 RGB 在 GPU 双线性采样时渗入深色角色轮廓产生白边，同时省去每帧重绘开销）。
    pub fn render_backdrop(
        &self,
        config: &RenderConfig,
        fb: &mut FrameBuffer,
    ) -> Result<(), SkinError> {
        fb.prepare(config.width, config.height, false, true, true)?;
        let (_, view_proj) = compute_camera_matrices(fb.width() as f32, fb.height() as f32, config);
        if let Some(spotlight) = config.spotlight {
            draw_stage_spotlight(view_proj, spotlight, fb);
        }
        if config.ground_shadow {
            draw_ground_shadow(view_proj, fb);
        }
        resolve_backdrop_only_to_bgra(fb);
        Ok(())
    }

    /// 仅将舞台聚光灯与脚底阴影光栅化并直接解析写入调用方提供的 `out_bgra` 缓冲。
    ///
    /// 跳过 `fb` 内部 `output_bgra` 分配，避免额外整帧拷贝。
    pub fn render_backdrop_into_bgra(
        &self,
        config: &RenderConfig,
        fb: &mut FrameBuffer,
        out_bgra: &mut Vec<u8>,
    ) -> Result<(), SkinError> {
        fb.prepare(config.width, config.height, false, true, false)?;
        let (_, view_proj) = compute_camera_matrices(fb.width() as f32, fb.height() as f32, config);
        if let Some(spotlight) = config.spotlight {
            draw_stage_spotlight(view_proj, spotlight, fb);
        }
        if config.ground_shadow {
            draw_ground_shadow(view_proj, fb);
        }
        resolve_backdrop_only_into_bgra(fb, out_bgra);
        Ok(())
    }

    /// 将玩家模型及可选披风按指定姿态与配置光栅化到 `fb` 中（支持双 Pass 半透明混合）。
    pub fn render_with_cape(
        &self,
        model: &PlayerModel,
        texture: &SkinTexture,
        cape: Option<&CapeTexture>,
        pose: &Pose,
        config: &RenderConfig,
        fb: &mut FrameBuffer,
    ) -> Result<(), SkinError> {
        let need_backdrop = config.spotlight.is_some() || config.ground_shadow;
        fb.prepare(
            config.width,
            config.height,
            config.ssaa,
            need_backdrop,
            true,
        )?;
        self.rasterize_scene(model, texture, cape, pose, config, fb);
        resolve_to_bgra(fb, !need_backdrop);
        Ok(())
    }

    /// 将玩家模型及可选披风光栅化并直接解析写入 `out_bgra` 缓冲。
    ///
    /// 与 [`Self::render_with_cape`] 相比：
    /// - 不在 `fb` 内部分配或保留 `output_bgra` 副本；
    /// - 当 `config.spotlight.is_none() && !config.ground_shadow` 时同步跳过背景层缓冲分配与清零；
    /// - 解析结果直接写入调用方传入的 `out_bgra`，可直接移交给 `RgbaImage::from_raw` 消除每帧整帧拷贝。
    #[allow(clippy::too_many_arguments)]
    pub fn render_with_cape_into_bgra(
        &self,
        model: &PlayerModel,
        texture: &SkinTexture,
        cape: Option<&CapeTexture>,
        pose: &Pose,
        config: &RenderConfig,
        fb: &mut FrameBuffer,
        out_bgra: &mut Vec<u8>,
    ) -> Result<(), SkinError> {
        let need_backdrop = config.spotlight.is_some() || config.ground_shadow;
        fb.prepare(
            config.width,
            config.height,
            config.ssaa,
            need_backdrop,
            false,
        )?;
        self.rasterize_scene(model, texture, cape, pose, config, fb);
        fb.resolve_into_bgra(!need_backdrop, out_bgra);
        Ok(())
    }

    /// 执行场景背景层与双 Pass 三角形光栅化（不含最终解析）。
    fn rasterize_scene(
        &self,
        model: &PlayerModel,
        texture: &SkinTexture,
        cape: Option<&CapeTexture>,
        pose: &Pose,
        config: &RenderConfig,
        fb: &mut FrameBuffer,
    ) {
        let (view, view_proj) =
            compute_camera_matrices(fb.width() as f32, fb.height() as f32, config);

        let root_rot = Mat4::from_rotation_y(config.yaw_rad);
        let lights = LightRig::default();

        // 0. 舞台聚光灯光晕与脚底光斑（最底层，零 Z-Write）
        if let Some(spotlight) = config.spotlight {
            draw_stage_spotlight(view_proj, spotlight, fb);
        }

        // 1. 脚底柔和椭圆阴影（先于角色绘制且不写 Z-Buffer，避免与脚底 Z-fighting）
        if config.ground_shadow {
            draw_ground_shadow(view_proj, fb);
        }

        // 2. Pass 1：渲染全部不透明与 Alpha Cutout 三角形（层级骨骼世界矩阵：Body 带动头/双臂/披风）
        let mut translucent_queue: Vec<TranslucentDraw<'_>> = Vec::new();
        let skin_sampler = |u: f32, v: f32| texture.sample_nearest(u, v);

        let body_pivot = model
            .parts()
            .iter()
            .find(|p| p.bone == BoneId::Body)
            .map_or(Vec3::new(0.0, -0.25, 0.0), |p| p.pivot);
        let body_world =
            root_rot * Mat4::from_translation(body_pivot) * pose.matrix_for(BoneId::Body);

        for part in model.parts() {
            let part_world = if part.bone == BoneId::Body {
                body_world
            } else if part.bone.is_child_of_body() {
                body_world * Mat4::from_translation(part.pivot) * pose.matrix_for(part.bone)
            } else {
                root_rot * Mat4::from_translation(part.pivot) * pose.matrix_for(part.bone)
            };
            let mvp = view_proj * part_world;

            for tri in &part.opaque_tris {
                rasterize_triangle(tri, mvp, part_world, lights, &skin_sampler, false, fb);
            }

            if !part.translucent_tris.is_empty() {
                let model_view = view * part_world;
                for tri in &part.translucent_tris {
                    let centroid =
                        (tri.verts[0].pos + tri.verts[1].pos + tri.verts[2].pos) * (1.0 / 3.0);
                    let view_z = model_view.transform_point3(centroid).z;
                    translucent_queue.push(TranslucentDraw {
                        view_z,
                        tri,
                        mvp,
                        world: part_world,
                    });
                }
            }
        }

        // 可选披风渲染（挂在 Body 上，随上半身一起倾斜）
        if let Some(cape_tex) = cape {
            let cape_part = model.cape_part();
            let cape_world = body_world
                * Mat4::from_translation(cape_part.pivot)
                * pose.matrix_for(cape_part.bone);
            let cape_mvp = view_proj * cape_world;
            let cape_sampler = |u: f32, v: f32| cape_tex.sample_nearest(u, v);

            for tri in &cape_part.opaque_tris {
                rasterize_triangle(tri, cape_mvp, cape_world, lights, &cape_sampler, false, fb);
            }
        }

        // 3. Pass 2：半透明三角形按视图深度从远到近排序，深度测试但不写 Z-Buffer + 预乘 Source-Over 混合
        if !translucent_queue.is_empty() {
            translucent_queue.sort_unstable_by(|a, b| a.view_z.total_cmp(&b.view_z));
            for item in &translucent_queue {
                rasterize_triangle(
                    item.tri,
                    item.mvp,
                    item.world,
                    lights,
                    &skin_sampler,
                    true,
                    fb,
                );
            }
        }
    }
}

/// 计算统一的透视相机 `view` 与 `view_proj` 矩阵（角色与独立背景层严格对齐）。
fn compute_camera_matrices(rw: f32, rh: f32, config: &RenderConfig) -> (Mat4, Mat4) {
    let aspect = rw / rh.max(1.0);
    let fov_y = 36.0_f32.to_radians();
    let proj = Mat4::perspective_rh(fov_y, aspect, 0.1, 20.0);

    let base_dist = config.camera_distance.clamp(2.8, 7.0);
    let dist = if aspect < 0.62 {
        base_dist * (0.62 / aspect)
    } else {
        base_dist
    };
    let pitch = config.pitch_rad.clamp(-0.6, 0.6);
    let eye = Vec3::new(0.0, dist * pitch.sin() + 0.05, dist * pitch.cos());
    let target = Vec3::new(0.0, config.camera_target_y, 0.0);
    let view = Mat4::look_at_rh(eye, target, Vec3::Y);
    (view, proj * view)
}

struct TranslucentDraw<'a> {
    view_z: f32,
    tri: &'a Triangle,
    mvp: Mat4,
    world: Mat4,
}

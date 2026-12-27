//! 纯 Rust CPU 软光栅化管线（Z-Buffer + 最近邻采样 + Flat 光照 + 4× RGSS MSAA）。

mod backdrop;
mod framebuffer;
mod triangle;

use glam::{Mat4, Vec3};

pub use self::backdrop::SpotlightConfig;
use self::backdrop::{draw_ground_shadow, draw_stage_spotlight};
pub use self::framebuffer::FrameBuffer;
use self::framebuffer::resolve_to_bgra;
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
        fb.prepare(config.width, config.height, config.ssaa)?;

        let rw = fb.width() as f32;
        let rh = fb.height() as f32;
        let aspect = rw / rh.max(1.0);

        // 透视相机：FOV 36°，距离约 4.35 单位，保证不同宽高比下角色完整居中留白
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
        let target_y = if config.spotlight.is_some() {
            -0.08
        } else {
            -0.02
        };
        let target = Vec3::new(0.0, target_y, 0.0);
        let view = Mat4::look_at_rh(eye, target, Vec3::Y);
        let view_proj = proj * view;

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

        // 4. 解析 4× RGSS MSAA 样本并与 1× 背景层合成到最终 BGRA 输出缓冲
        resolve_to_bgra(fb);
        Ok(())
    }
}

struct TranslucentDraw<'a> {
    view_z: f32,
    tri: &'a Triangle,
    mvp: Mat4,
    world: Mat4,
}

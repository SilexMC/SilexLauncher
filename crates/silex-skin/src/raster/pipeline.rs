//! 软光栅化场景编排管线：背景层、骨骼层级变换与双 Pass 三角形提交。

use glam::{Mat4, Vec3};

use super::backdrop::{draw_ground_shadow, draw_stage_spotlight};
use super::camera::{RenderConfig, compute_camera_matrices};
use super::framebuffer::FrameBuffer;
use super::triangle::{LightRig, TrianglePass, rasterize_triangle};
use crate::error::SkinError;
use crate::model::{BoneId, PlayerModel, Pose, Triangle};
use crate::texture::{ArmorSlot, ArmorTexture, CapeTexture, SkinTexture};

/// CPU 软光栅化渲染器（无状态、可并发调用）。
#[derive(Debug, Default, Clone, Copy)]
pub struct Renderer;

impl Renderer {
    /// 创建默认软光栅化渲染器。
    #[must_use]
    pub fn new() -> Self {
        Self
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
        fb.resolve_backdrop_only_into_bgra(out_bgra);
        Ok(())
    }

    /// 将玩家模型及可选披风按指定姿态与配置光栅化到 `fb` 中（支持双 Pass 半透明混合）。
    pub(crate) fn render_with_cape(
        &self,
        scene: &SkinScene<'_>,
        fb: &mut FrameBuffer,
    ) -> Result<(), SkinError> {
        let need_backdrop = scene.config.spotlight.is_some() || scene.config.ground_shadow;
        fb.prepare(
            scene.config.width,
            scene.config.height,
            scene.config.ssaa,
            need_backdrop,
            true,
        )?;
        self.rasterize_scene(scene, fb);
        fb.resolve_to_bgra(!need_backdrop);
        Ok(())
    }
}

/// 单个盔甲槽位的渲染参数。
#[derive(Debug, Clone, Copy)]
pub struct ArmorSlotRender<'a> {
    /// 合成后的 `64×32`（或高清 `2:1`）盔甲纹理。
    pub texture: &'a ArmorTexture,
    /// 是否启用附魔紫光流光效果。
    pub enchanted: bool,
}

/// 角色 4 槽位盔甲叠加层与附魔流光动画相位。
#[derive(Debug, Clone, Copy, Default)]
pub struct ArmorOverlay<'a> {
    /// 头盔槽位（Layer 1）。
    pub helmet: Option<ArmorSlotRender<'a>>,
    /// 胸甲槽位（Layer 1）。
    pub chestplate: Option<ArmorSlotRender<'a>>,
    /// 护腿槽位（Layer 2）。
    pub leggings: Option<ArmorSlotRender<'a>>,
    /// 靴子槽位（Layer 1）。
    pub boots: Option<ArmorSlotRender<'a>>,
    /// 附魔紫光流光滚动相位。
    pub glint_phase: f32,
}

impl<'a> ArmorOverlay<'a> {
    /// 读取指定盔甲槽位的渲染配置。
    #[must_use]
    #[inline]
    fn slot(&self, slot: ArmorSlot) -> Option<ArmorSlotRender<'a>> {
        match slot {
            ArmorSlot::Helmet => self.helmet,
            ArmorSlot::Chestplate => self.chestplate,
            ArmorSlot::Leggings => self.leggings,
            ArmorSlot::Boots => self.boots,
        }
    }
}

/// 单帧 3D 皮肤软光栅渲染场景输入。
#[derive(Clone, Copy)]
pub struct SkinScene<'a> {
    /// 玩家骨骼网格模型。
    pub model: &'a PlayerModel,
    /// 皮肤贴图。
    pub texture: &'a SkinTexture,
    /// 可选披风贴图。
    pub cape: Option<&'a CapeTexture>,
    /// 可选 3D 盔甲叠加层与附魔流光配置。
    pub armor: Option<&'a ArmorOverlay<'a>>,
    /// 当前骨骼姿态。
    pub pose: &'a Pose,
    /// 相机与光影配置。
    pub config: &'a RenderConfig,
}

impl Renderer {
    /// 将玩家模型及可选披风光栅化并直接解析写入 `out_bgra` 缓冲。
    ///
    /// 与 [`Self::render_with_cape`] 相比：
    /// - 不在 `fb` 内部分配或保留 `output_bgra` 副本；
    /// - 当 `config.spotlight.is_none() && !config.ground_shadow` 时同步跳过背景层缓冲分配与清零；
    /// - 解析结果直接写入调用方传入的 `out_bgra`，可直接移交给 `RgbaImage::from_raw` 消除每帧整帧拷贝。
    pub fn render_with_cape_into_bgra(
        &self,
        scene: &SkinScene<'_>,
        fb: &mut FrameBuffer,
        out_bgra: &mut Vec<u8>,
    ) -> Result<(), SkinError> {
        let need_backdrop = scene.config.spotlight.is_some() || scene.config.ground_shadow;
        fb.prepare(
            scene.config.width,
            scene.config.height,
            scene.config.ssaa,
            need_backdrop,
            false,
        )?;
        self.rasterize_scene(scene, fb);
        fb.resolve_into_bgra(!need_backdrop, out_bgra);
        Ok(())
    }

    /// 执行场景背景层与双 Pass 三角形光栅化（不含最终解析）。
    fn rasterize_scene(&self, scene: &SkinScene<'_>, fb: &mut FrameBuffer) {
        let SkinScene {
            model,
            texture,
            cape,
            armor,
            pose,
            config,
        } = *scene;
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
            let part_world = compute_part_world(part.bone, part.pivot, root_rot, body_world, pose);
            let mvp = view_proj * part_world;
            let opaque_pass = TrianglePass {
                mvp,
                world: part_world,
                lights,
                translucent_pass: false,
            };

            for tri in &part.opaque_tris {
                rasterize_triangle(tri, &opaque_pass, &skin_sampler, fb);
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
            let cape_pass = TrianglePass {
                mvp: cape_mvp,
                world: cape_world,
                lights,
                translucent_pass: false,
            };

            for tri in &cape_part.opaque_tris {
                rasterize_triangle(tri, &cape_pass, &cape_sampler, fb);
            }
        }

        // 可选 3D 盔甲叠加层（Pass 1 Alpha Cutout，透明开孔区域完全镂空不遮挡皮肤）
        if let Some(overlay) = armor {
            for slot in ArmorSlot::ALL {
                let Some(slot_render) = overlay.slot(slot) else {
                    continue;
                };
                let armor_sampler = |u: f32, v: f32| {
                    let mut texel = slot_render.texture.sample_nearest(u, v);
                    if slot_render.enchanted && texel[3] > 0 {
                        apply_enchant_glint(&mut texel, u, v, overlay.glint_phase);
                    }
                    texel
                };
                for part in model.armor_parts(slot) {
                    let part_world =
                        compute_part_world(part.bone, part.pivot, root_rot, body_world, pose);
                    let armor_pass = TrianglePass {
                        mvp: view_proj * part_world,
                        world: part_world,
                        lights,
                        translucent_pass: false,
                    };
                    for tri in &part.opaque_tris {
                        rasterize_triangle(tri, &armor_pass, &armor_sampler, fb);
                    }
                }
            }
        }

        // 3. Pass 2：半透明三角形按视图深度从远到近排序，深度测试但不写 Z-Buffer + 预乘 Source-Over 混合
        if !translucent_queue.is_empty() {
            translucent_queue.sort_unstable_by(|a, b| a.view_z.total_cmp(&b.view_z));
            for item in &translucent_queue {
                let pass = TrianglePass {
                    mvp: item.mvp,
                    world: item.world,
                    lights,
                    translucent_pass: true,
                };
                rasterize_triangle(item.tri, &pass, &skin_sampler, fb);
            }
        }
    }
}

/// 按骨骼父子层级计算单个部件的世界变换矩阵。
#[inline]
fn compute_part_world(
    bone: BoneId,
    pivot: Vec3,
    root_rot: Mat4,
    body_world: Mat4,
    pose: &Pose,
) -> Mat4 {
    if bone == BoneId::Body {
        body_world
    } else if bone.is_child_of_body() {
        body_world * Mat4::from_translation(pivot) * pose.matrix_for(bone)
    } else {
        root_rot * Mat4::from_translation(pivot) * pose.matrix_for(bone)
    }
}

/// 对附魔盔甲非透明像素叠加克制的斜向滚动双频紫光流光（主色 `[178, 92, 255]`）。
#[inline]
fn apply_enchant_glint(texel: &mut [u8; 4], u: f32, v: f32, phase: f32) {
    // 盔甲贴图宽高比为 2:1，对 u 乘以 2 使斜纹在像素空间保持约 45 度倾角
    let u2 = u * 2.0;
    let w1 = (u2 * 7.0 + v * 5.0 - phase * 1.4).sin() * 0.5 + 0.5;
    let w2 = (u2 * 11.0 - v * 8.0 + phase * 0.95).sin() * 0.5 + 0.5;
    let wave = w1 * w1 * 0.65 + w2 * w2 * 0.35;
    // 克制叠加系数，既呈现流动紫光又保留底图与纹饰细节
    let strength = 0.08 + 0.26 * wave;

    texel[0] = (f32::from(texel[0]) + 178.0 * strength).min(255.0) as u8;
    texel[1] = (f32::from(texel[1]) + 92.0 * strength).min(255.0) as u8;
    texel[2] = (f32::from(texel[2]) + 255.0 * strength).min(255.0) as u8;
}

struct TranslucentDraw<'a> {
    view_z: f32,
    tri: &'a Triangle,
    mvp: Mat4,
    world: Mat4,
}

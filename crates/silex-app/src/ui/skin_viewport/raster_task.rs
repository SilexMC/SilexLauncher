//! 3D 皮肤视口后台异步光栅化调度与独立舞台背景层缓存。

use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui_kit::{Context, RenderImage, Window};
use image::{Frame, RgbaImage};
use silex_skin::{FrameBuffer, RenderConfig, SpotlightConfig};

use super::{INERTIA_STOP_EPS, SkinViewport, VIEWPORT_LOGICAL_H, VIEWPORT_LOGICAL_W};
use crate::ui::theme::SilexThemeMode;

/// 待机动画节流间隔（在高刷 120Hz/144Hz 屏上稳定锁定在 ~60fps，在 60Hz 屏上每 VSync 帧稳定出帧）。
const IDLE_MIN_FRAME_INTERVAL: Duration = Duration::from_millis(14);
/// 常规展示时的 3D 相机距离（聚焦试穿时平滑拉近 0.45 至 3.90）。
const BASE_CAMERA_DISTANCE: f32 = 4.35;
/// 聚焦推镜时的相机拉近幅度。
const FOCUS_ZOOM_CAMERA_DELTA: f32 = 0.45;

impl SkinViewport {
    /// 按需重建独立缓存的聚光灯与脚底阴影层（与前景角色完全解耦，杜绝 GPU 双线性采样白边）。
    fn rebuild_backdrop_if_needed(&mut self, out_w: u32, out_h: u32, theme_mode: SilexThemeMode) {
        let desired_backdrop_key = (out_w, out_h, theme_mode);
        if self.render.backdrop_key == Some(desired_backdrop_key) {
            return;
        }

        let mut bg_cfg = RenderConfig::new(out_w, out_h);
        bg_cfg.ssaa = false;
        bg_cfg.camera_distance = BASE_CAMERA_DISTANCE;
        bg_cfg.camera_target_y = -0.08;
        bg_cfg.ground_shadow = true;
        bg_cfg.spotlight = Some(match theme_mode {
            SilexThemeMode::Dark => SpotlightConfig::studio_dark(),
            SilexThemeMode::Light => SpotlightConfig::studio_light(),
        });

        let mut bg_fb = FrameBuffer::new();
        let byte_len = (out_w as usize)
            .saturating_mul(out_h as usize)
            .saturating_mul(4);
        let mut bgra_buf = Vec::with_capacity(byte_len);

        if self
            .render
            .renderer
            .render_backdrop_into_bgra(&bg_cfg, &mut bg_fb, &mut bgra_buf)
            .is_ok()
            && let Some(bgra) = RgbaImage::from_raw(bg_fb.width(), bg_fb.height(), bgra_buf)
        {
            let next_bg = Arc::new(RenderImage::new(vec![Frame::new(bgra)]));
            if let Some(prev_bg) = self.render.backdrop_frame.replace(next_bg) {
                self.render.stale_frames.push(prev_bg);
            }
            self.render.backdrop_key = Some(desired_backdrop_key);
        }
    }

    /// 按需向后台线程提交一次异步 CPU 软光栅任务（主 UI 线程零阻塞）。
    pub(super) fn schedule_rasterize_if_needed(
        &mut self,
        window: &mut Window,
        theme_mode: SilexThemeMode,
        cx: &mut Context<Self>,
    ) {
        self.flush_stale_frames(window);

        if self.assets.model.is_none() || self.assets.texture.is_none() {
            if let Some(old_img) = self.render.current_frame.take()
                && let Err(err) = window.drop_image(old_img)
            {
                tracing::warn!(%err, "failed to drop empty SkinViewport RenderImage");
            }
            return;
        }

        // 窗口失焦时严格停帧（0% CPU）
        if !window.is_window_active() {
            if self.render.current_frame.is_some() {
                return;
            }
        } else {
            // 窗口激活时紧贴 VSync 驱动待机动画节拍
            window.request_animation_frame();
        }

        // 上一帧后台任务尚未完成时直接跳过（天然背压，绝不堆积渲染队列）
        if self.render.render_in_flight {
            return;
        }

        let is_fast_motion =
            self.orbit.is_dragging || self.orbit.yaw_velocity.abs() > INERTIA_STOP_EPS;
        let ready_for_next_frame = is_fast_motion
            || self.render.dirty
            || self
                .render
                .last_submit_at
                .is_none_or(|t| t.elapsed() >= IDLE_MIN_FRAME_INTERVAL);

        if !ready_for_next_frame && self.render.current_frame.is_some() {
            return;
        }

        self.step_clock();

        let (Some(model), Some(texture)) = (
            self.assets.model.as_ref().map(Arc::clone),
            self.assets.texture.as_ref().map(Arc::clone),
        ) else {
            return;
        };

        // 始终按屏幕真实 HiDPI 物理像素 1:1 渲染（彻底杜绝高分屏缩放模糊）；
        // 拖拽旋转期间临时使用 1× 保证极致跟手，其余时间开启 4× RGSS MSAA。
        let dpr = window.scale_factor().clamp(1.0, 2.0);
        let out_w = ((VIEWPORT_LOGICAL_W as f32) * dpr).round().max(1.0) as u32;
        let out_h = ((VIEWPORT_LOGICAL_H as f32) * dpr).round().max(1.0) as u32;

        // 1. 按需重建独立缓存的聚光灯 + 脚底阴影层
        self.rebuild_backdrop_if_needed(out_w, out_h, theme_mode);

        // 2. 纯前景角色配置（背景层独立叠加，且跳过背景缓冲分配与整帧 BGRA 拷贝）
        let mut cfg = RenderConfig::new(out_w, out_h);
        cfg.ssaa = self.render.msaa_enabled && !self.orbit.is_dragging;
        cfg.yaw_rad = self.orbit.yaw_rad;
        cfg.camera_distance =
            BASE_CAMERA_DISTANCE - FOCUS_ZOOM_CAMERA_DELTA * self.orbit.focus_zoom;
        cfg.camera_target_y = -0.08;
        cfg.ground_shadow = false;
        cfg.spotlight = None;

        let active_cape = if self.assets.cape_enabled {
            self.assets.cape.as_ref().map(Arc::clone)
        } else {
            None
        };
        let has_armor = self.assets.armor.has_any();
        let armor_slots = self.assets.armor.slots.clone();
        let glint_phase = self.assets.armor.glint_phase;
        let pose = self.assets.current_pose;
        let renderer = self.render.renderer;
        let job_gen = self.render.generation;
        let mut fb = self.render.fb.take().unwrap_or_default();

        self.render.render_in_flight = true;
        self.render.last_submit_at = Some(Instant::now());
        self.render.dirty = false;

        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    let out_len = (cfg.width as usize)
                        .saturating_mul(cfg.height as usize)
                        .saturating_mul(4);
                    let mut out_bgra = Vec::with_capacity(out_len);
                    let armor_overlay = has_armor.then(|| silex_skin::ArmorOverlay {
                        helmet: armor_slots[0]
                            .as_ref()
                            .map(|slot| silex_skin::ArmorSlotRender {
                                texture: &slot.texture,
                                enchanted: slot.enchanted,
                            }),
                        chestplate: armor_slots[1].as_ref().map(|slot| {
                            silex_skin::ArmorSlotRender {
                                texture: &slot.texture,
                                enchanted: slot.enchanted,
                            }
                        }),
                        leggings: armor_slots[2]
                            .as_ref()
                            .map(|slot| silex_skin::ArmorSlotRender {
                                texture: &slot.texture,
                                enchanted: slot.enchanted,
                            }),
                        boots: armor_slots[3]
                            .as_ref()
                            .map(|slot| silex_skin::ArmorSlotRender {
                                texture: &slot.texture,
                                enchanted: slot.enchanted,
                            }),
                        glint_phase,
                    });
                    let render_res = renderer.render_with_cape_into_bgra(
                        &silex_skin::SkinScene {
                            model: &model,
                            texture: &texture,
                            cape: active_cape.as_deref(),
                            armor: armor_overlay.as_ref(),
                            pose: &pose,
                            config: &cfg,
                        },
                        &mut fb,
                        &mut out_bgra,
                    );
                    let next_image = match render_res {
                        Ok(()) => RgbaImage::from_raw(fb.width(), fb.height(), out_bgra)
                            .map(|bgra| Arc::new(RenderImage::new(vec![Frame::new(bgra)]))),
                        Err(err) => {
                            tracing::warn!(%err, "failed to rasterize 3D skin preview frame");
                            None
                        }
                    };
                    (fb, next_image)
                })
                .await;

            drop(this.update(cx, |vp, cx| {
                vp.render.render_in_flight = false;
                let (returned_fb, next_image) = result;
                if vp.render.generation == job_gen {
                    vp.render.fb = Some(returned_fb);
                    if let Some(img) = next_image {
                        if let Some(prev_img) = vp.render.current_frame.replace(img) {
                            vp.render.stale_frames.push(prev_img);
                        }
                        cx.notify();
                    }
                }
            }));
        })
        .detach();
    }
}

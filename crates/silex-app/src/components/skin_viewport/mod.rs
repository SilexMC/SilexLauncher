//! 3D 皮肤实时预览视口组件（`SkinViewport`）。
//!
//! 清晰度、帧率与防泄漏约束：
//! - 跟随 `window.scale_factor()` 按物理像素 1:1 渲染，彻底消除 HiDPI 下的缩放模糊；
//! - 窗口激活且位于衣柜页时统一由 `window.request_animation_frame()` 紧贴显示器 VSync 驱动（上限 60fps，彻底消除 Windows 15.6ms 后台定时器抖动）；
//! - 窗口失焦或切页离开衣柜时立即停止请求动画帧（0% CPU），切页时同步调用 `window.drop_image` 并缩容 CPU 帧缓冲。

use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Context, InteractiveElement, IntoElement, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, ObjectFit, ParentElement, Render, RenderImage, Styled, StyledImage as _,
    Subscription, Window, div, img, px,
};
use image::{Frame, RgbaImage};
use silex_skin::{
    AnimPlayer, CapeTexture, FrameBuffer, PlayerModel, Pose, RenderConfig, Renderer, SkinTexture,
    SkinVariant,
};

/// 拖动旋转灵敏度（弧度 / 逻辑像素）。
const DRAG_RAD_PER_PX: f32 = 0.012;
/// 待机动画节流间隔（在高刷 120Hz/144Hz 屏上稳定锁定在 ~60fps，在 60Hz 屏上每 VSync 帧稳定出帧）。
const IDLE_MIN_FRAME_INTERVAL: Duration = Duration::from_millis(14);
/// 惯性角速度指数衰减速率（每秒）。
const INERTIA_DAMPING: f32 = 8.0;
/// 低于该角速度（弧度/秒）时停止惯性滑行。
const INERTIA_STOP_EPS: f32 = 0.04;
/// 默认角色初始展示旋转角（轻微侧身展示立体外层与厚度）。
pub(crate) const DEFAULT_YAW_RAD: f32 = -0.38;
/// 视口逻辑显示尺寸（宽度，逻辑 px；实际渲染会自动乘以 HiDPI `scale_factor`）。
const VIEWPORT_LOGICAL_W: u32 = 300;
/// 视口逻辑显示尺寸（高度，逻辑 px；实际渲染会自动乘以 HiDPI `scale_factor`）。
const VIEWPORT_LOGICAL_H: u32 = 420;

/// 单一实时 3D 皮肤预览视口实体。
pub(crate) struct SkinViewport {
    renderer: Renderer,
    model: Option<PlayerModel>,
    texture: Option<SkinTexture>,
    preferred_variant: SkinVariant,
    cape: Option<CapeTexture>,
    cape_enabled: bool,
    anim: AnimPlayer,
    current_pose: Pose,
    fb: FrameBuffer,
    current_frame: Option<Arc<RenderImage>>,
    yaw_rad: f32,
    yaw_velocity: f32,
    ssaa: bool,
    is_dragging: bool,
    last_drag_x: f32,
    last_drag_at: Option<Instant>,
    last_tick_at: Instant,
    last_render_at: Option<Instant>,
    dirty: bool,
    _activation_sub: Subscription,
}

impl SkinViewport {
    /// 构造默认 3D 皮肤视口（未加载皮肤时保持空态，等待导入或账号同步）。
    pub(crate) fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let activation_sub = cx.observe_window_activation(window, |this, window, cx| {
            if !window.is_window_active() {
                this.is_dragging = false;
                this.yaw_velocity = 0.0;
            } else {
                this.last_tick_at = Instant::now();
                this.dirty = true;
                cx.notify();
            }
        });

        Self {
            renderer: Renderer::new(),
            model: None,
            texture: None,
            preferred_variant: SkinVariant::Classic,
            cape: None,
            cape_enabled: true,
            anim: AnimPlayer::default(),
            current_pose: Pose::identity(),
            fb: FrameBuffer::new(),
            current_frame: None,
            yaw_rad: DEFAULT_YAW_RAD,
            yaw_velocity: 0.0,
            ssaa: true,
            is_dragging: false,
            last_drag_x: 0.0,
            last_drag_at: None,
            last_tick_at: Instant::now(),
            last_render_at: None,
            dirty: true,
            _activation_sub: activation_sub,
        }
    }

    /// 当前模型变体（Classic / Slim）。
    pub(crate) fn variant(&self) -> SkinVariant {
        self.model
            .as_ref()
            .map_or(self.preferred_variant, PlayerModel::variant)
    }

    /// 是否开启 2× SSAA 抗锯齿。
    pub(crate) fn ssaa_enabled(&self) -> bool {
        self.ssaa
    }

    /// 是否启用披风显示。
    pub(crate) fn cape_enabled(&self) -> bool {
        self.cape_enabled
    }

    /// 切换 Classic / Slim 模型变体并在已加载皮肤时重建局部静态网格。
    pub(crate) fn set_variant(&mut self, variant: SkinVariant, cx: &mut Context<Self>) {
        self.preferred_variant = variant;
        if let Some(tex) = self.texture.as_ref()
            && self.model.as_ref().is_none_or(|m| m.variant() != variant)
        {
            self.model = Some(PlayerModel::build_for_texture(variant, tex));
            self.dirty = true;
            cx.notify();
        }
    }

    /// 切换当前展示的皮肤纹理与可选变体，并重建 3D 外层网格缓存。
    pub(crate) fn set_skin(
        &mut self,
        texture: SkinTexture,
        variant: Option<SkinVariant>,
        cx: &mut Context<Self>,
    ) {
        let next_variant = variant.unwrap_or_else(|| self.variant());
        self.preferred_variant = next_variant;
        self.model = Some(PlayerModel::build_for_texture(next_variant, &texture));
        self.texture = Some(texture);
        self.dirty = true;
        cx.notify();
    }

    /// 清空当前展示的皮肤与模型。
    pub(crate) fn clear_skin(&mut self, cx: &mut Context<Self>) {
        self.model = None;
        self.texture = None;
        self.dirty = true;
        cx.notify();
    }

    /// 替换当前披风纹理（传入 `None` 可清除披风）。
    pub(crate) fn set_cape(&mut self, cape: Option<CapeTexture>, cx: &mut Context<Self>) {
        self.cape = cape;
        self.dirty = true;
        cx.notify();
    }

    /// 开关披风显示并标记重绘。
    pub(crate) fn set_cape_enabled(&mut self, enabled: bool, cx: &mut Context<Self>) {
        if self.cape_enabled != enabled {
            self.cape_enabled = enabled;
            self.dirty = true;
            cx.notify();
        }
    }

    /// 开关抗锯齿并标记重绘。
    pub(crate) fn set_ssaa(&mut self, enabled: bool, cx: &mut Context<Self>) {
        if self.ssaa != enabled {
            self.ssaa = enabled;
            self.dirty = true;
            cx.notify();
        }
    }

    /// 复位旋转视角至默认角度并清空惯性。
    pub(crate) fn reset_view(&mut self, cx: &mut Context<Self>) {
        self.yaw_rad = DEFAULT_YAW_RAD;
        self.yaw_velocity = 0.0;
        self.dirty = true;
        cx.notify();
    }

    /// 切页离开衣柜时主动调用：立即回收 GPUI GPU 纹理并释放 CPU 帧缓冲。
    pub(crate) fn release(&mut self, window: &mut Window, _cx: &mut Context<Self>) {
        self.is_dragging = false;
        self.yaw_velocity = 0.0;
        self.last_render_at = None;
        self.dirty = true;
        if let Some(old_img) = self.current_frame.take()
            && let Err(err) = window.drop_image(old_img)
        {
            tracing::warn!(%err, "failed to drop SkinViewport RenderImage on page leave");
        }
        self.fb.shrink_and_clear();
    }

    /// 推进一次动画与惯性时间步。
    fn step_clock(&mut self) {
        let now = Instant::now();
        let dt = now
            .saturating_duration_since(self.last_tick_at)
            .as_secs_f32()
            .clamp(0.0, 0.1);
        if dt <= 1e-5 {
            return;
        }
        self.last_tick_at = now;

        if !self.is_dragging && self.yaw_velocity.abs() > INERTIA_STOP_EPS {
            self.yaw_rad += self.yaw_velocity * dt;
            self.yaw_velocity *= (-INERTIA_DAMPING * dt).exp();
            if self.yaw_velocity.abs() <= INERTIA_STOP_EPS {
                self.yaw_velocity = 0.0;
            }
        }

        self.current_pose = self.anim.advance(dt);
        self.dirty = true;
    }

    fn handle_mouse_down(
        &mut self,
        event: &MouseDownEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.is_dragging = true;
        self.yaw_velocity = 0.0;
        self.last_drag_x = f32::from(event.position.x);
        self.last_drag_at = Some(Instant::now());
        cx.notify();
    }

    fn handle_mouse_move(
        &mut self,
        event: &MouseMoveEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.is_dragging {
            return;
        }
        let now = Instant::now();
        let x = f32::from(event.position.x);
        let dx = x - self.last_drag_x;
        self.last_drag_x = x;
        if dx.abs() < 0.01 {
            return;
        }

        let delta_yaw = dx * DRAG_RAD_PER_PX;
        self.yaw_rad += delta_yaw;

        if let Some(prev_at) = self.last_drag_at {
            let dt = now.saturating_duration_since(prev_at).as_secs_f32();
            if dt > 0.001 {
                let inst_vel = (delta_yaw / dt).clamp(-14.0, 14.0);
                self.yaw_velocity = self.yaw_velocity * 0.35 + inst_vel * 0.65;
            }
        }
        self.last_drag_at = Some(now);
        self.dirty = true;
        cx.notify();
    }

    fn handle_mouse_up(
        &mut self,
        _event: &MouseUpEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.is_dragging {
            self.is_dragging = false;
            if self
                .last_drag_at
                .is_some_and(|t| t.elapsed() > Duration::from_millis(80))
            {
                self.yaw_velocity = 0.0;
            }
            self.last_drag_at = None;
            self.dirty = true;
            cx.notify();
        }
    }

    /// 执行一次 CPU 软光栅化并替换 `current_frame`，同时立刻回收上一帧 GPU 纹理。
    fn rasterize_if_needed(&mut self, window: &mut Window) {
        if self.model.is_none() || self.texture.is_none() {
            if let Some(old_img) = self.current_frame.take()
                && let Err(err) = window.drop_image(old_img)
            {
                tracing::warn!(%err, "failed to drop empty SkinViewport RenderImage");
            }
            return;
        }

        // 窗口失焦时严格停帧（0% CPU）
        if !window.is_window_active() {
            if self.current_frame.is_some() {
                return;
            }
        } else {
            // 窗口激活时持续紧贴 VSync 请求下一帧，彻底消除后台定时器的 15.6ms 抖动
            window.request_animation_frame();
        }

        let is_fast_motion = self.is_dragging || self.yaw_velocity.abs() > INERTIA_STOP_EPS;
        let ready_for_next_frame = is_fast_motion
            || self.dirty
            || self
                .last_render_at
                .is_none_or(|t| t.elapsed() >= IDLE_MIN_FRAME_INTERVAL);

        if !ready_for_next_frame && self.current_frame.is_some() {
            return;
        }

        self.step_clock();

        let (Some(model), Some(texture)) = (self.model.as_ref(), self.texture.as_ref()) else {
            return;
        };

        // 按窗口 HiDPI 物理像素 1:1 渲染（例如 150% -> 450×630，200% -> 600×840），彻底消除模糊
        let dpr = window.scale_factor().clamp(1.0, 2.0);
        let phys_w = ((VIEWPORT_LOGICAL_W as f32) * dpr).round().max(1.0) as u32;
        let phys_h = ((VIEWPORT_LOGICAL_H as f32) * dpr).round().max(1.0) as u32;

        let mut cfg = RenderConfig::new(phys_w, phys_h);
        // HiDPI >= 1.5x 时物理像素本身已具备超采样精度，不再叠加 2× SSAA（防止 1200×1680 软光栅拖慢待机帧率）；
        // 仅在 100% 标准屏且非高速拖动时启用 2× SSAA（600×840，全程丝滑 60fps）
        cfg.ssaa = self.ssaa && !is_fast_motion && dpr < 1.5;
        cfg.yaw_rad = self.yaw_rad;

        let active_cape = if self.cape_enabled {
            self.cape.as_ref()
        } else {
            None
        };

        if let Err(err) = self.renderer.render_with_cape(
            model,
            texture,
            active_cape,
            &self.current_pose,
            &cfg,
            &mut self.fb,
        ) {
            tracing::warn!(%err, "failed to rasterize 3D skin preview frame");
            return;
        }

        let Some(bgra_image) = RgbaImage::from_raw(
            self.fb.width(),
            self.fb.height(),
            self.fb.bgra_bytes().to_vec(),
        ) else {
            tracing::warn!("SkinViewport BGRA buffer dimensions mismatch");
            return;
        };

        let next_image = Arc::new(RenderImage::new(vec![Frame::new(bgra_image)]));
        let prev_image = self.current_frame.replace(next_image);
        if let Some(old_img) = prev_image
            && let Err(err) = window.drop_image(old_img)
        {
            tracing::warn!(%err, "failed to drop previous SkinViewport RenderImage");
        }

        self.last_render_at = Some(Instant::now());
        self.dirty = false;
    }
}

impl Render for SkinViewport {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.rasterize_if_needed(window);

        let cursor_grab = if self.is_dragging {
            div().cursor_grabbing()
        } else {
            div().cursor_grab()
        };

        cursor_grab
            .id("skin-3d-viewport")
            .w_full()
            .flex_1()
            .min_h(px(320.0))
            .flex()
            .items_center()
            .justify_center()
            .overflow_hidden()
            .on_mouse_down(MouseButton::Left, cx.listener(Self::handle_mouse_down))
            .on_mouse_move(cx.listener(Self::handle_mouse_move))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::handle_mouse_up))
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::handle_mouse_up))
            .when_some(self.current_frame.clone(), |container, frame| {
                container.child(
                    img(frame)
                        .w(px(VIEWPORT_LOGICAL_W as f32))
                        .h(px(VIEWPORT_LOGICAL_H as f32))
                        .object_fit(ObjectFit::Contain),
                )
            })
    }
}

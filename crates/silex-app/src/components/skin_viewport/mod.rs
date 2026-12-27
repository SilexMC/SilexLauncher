//! 3D 皮肤实时预览视口组件（`SkinViewport`）。
//!
//! 清晰度、流畅度与防泄漏约束：
//! - 始终跟随 `window.scale_factor()` 按真实 HiDPI 物理像素 1:1 渲染，彻底消除高分屏缩放模糊；
//! - 支持 4× RGSS MSAA（旋转网格覆盖率抗锯齿）与 1× 快速模式两档切换，边缘丝滑且像素贴图 100% 锐利；
//! - CPU 软光栅化完全在后台工作线程异步执行，主 UI 线程 `render()` 零阻塞（拖动窗口与角色动作全程流畅）；
//! - 窗口失焦或切页离开衣柜时立即停帧（0% CPU），并回收全部 GPUI GPU 纹理与 CPU 帧缓冲。

mod raster_task;

use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Context, InteractiveElement, IntoElement, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, ObjectFit, ParentElement, Render, RenderImage, Styled, StyledImage as _,
    Subscription, Window, div, img, px,
};
use silex_skin::{
    AnimPlayer, CapeTexture, FrameBuffer, PlayerModel, Pose, Renderer, SkinTexture, SkinVariant,
};

use crate::theme::{SilexTheme, SilexThemeMode};

/// 拖动旋转灵敏度（弧度 / 逻辑像素）。
const DRAG_RAD_PER_PX: f32 = 0.012;
/// 惯性角速度指数衰减速率（每秒）。
const INERTIA_DAMPING: f32 = 8.0;
/// 低于该角速度（弧度/秒）时停止惯性滑行。
pub(super) const INERTIA_STOP_EPS: f32 = 0.04;
/// 默认角色初始展示旋转角（轻微侧身展示立体外层与厚度）。
pub(crate) const DEFAULT_YAW_RAD: f32 = -0.38;
/// 视口逻辑显示尺寸（宽度，逻辑 px；实际渲染会自动乘以 HiDPI `scale_factor`）。
pub(super) const VIEWPORT_LOGICAL_W: u32 = 420;
/// 视口逻辑显示尺寸（高度，逻辑 px；实际渲染会自动乘以 HiDPI `scale_factor`）。
pub(super) const VIEWPORT_LOGICAL_H: u32 = 540;

/// 单一实时 3D 皮肤预览视口实体（后台异步光栅化，主线程零阻塞）。
pub(crate) struct SkinViewport {
    pub(super) renderer: Renderer,
    pub(super) model: Option<Arc<PlayerModel>>,
    pub(super) texture: Option<Arc<SkinTexture>>,
    preferred_variant: SkinVariant,
    pub(super) cape: Option<Arc<CapeTexture>>,
    pub(super) cape_enabled: bool,
    anim: AnimPlayer,
    pub(super) current_pose: Pose,
    /// 可复用 CPU 帧缓冲（提交后台任务时移入工作线程，完成后归还，零锁竞争、零每帧重分配）。
    pub(super) fb: Option<FrameBuffer>,
    /// 独立缓存的舞台聚光灯与脚底阴影层（仅在尺寸或明暗主题变更时重建，彻底杜绝黑边白线并省去每帧重绘）。
    pub(super) backdrop_frame: Option<Arc<RenderImage>>,
    pub(super) backdrop_key: Option<(u32, u32, SilexThemeMode)>,
    pub(super) current_frame: Option<Arc<RenderImage>>,
    /// 已替换但尚未向 GPUI `Window` 归还显存的旧帧，在下次 `render` / `release` 时立即释放。
    pub(super) stale_frames: Vec<Arc<RenderImage>>,
    /// 当前是否已有后台光栅化任务在执行（天然背压，避免积压过期帧）。
    pub(super) render_in_flight: bool,
    /// 视口代际编号（`clear_skin` / `release` 时递增，自动丢弃过期后台帧）。
    pub(super) generation: u64,
    pub(super) yaw_rad: f32,
    pub(super) yaw_velocity: f32,
    /// 是否开启 4× RGSS MSAA 抗锯齿（默认开启）。
    pub(super) msaa_enabled: bool,
    pub(super) is_dragging: bool,
    drag_moved_px: f32,
    last_drag_x: f32,
    last_drag_at: Option<Instant>,
    last_tick_at: Instant,
    pub(super) last_submit_at: Option<Instant>,
    pub(super) dirty: bool,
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
            fb: Some(FrameBuffer::new()),
            backdrop_frame: None,
            backdrop_key: None,
            current_frame: None,
            stale_frames: Vec::new(),
            render_in_flight: false,
            generation: 0,
            yaw_rad: DEFAULT_YAW_RAD,
            yaw_velocity: 0.0,
            msaa_enabled: true,
            is_dragging: false,
            drag_moved_px: 0.0,
            last_drag_x: 0.0,
            last_drag_at: None,
            last_tick_at: Instant::now(),
            last_submit_at: None,
            dirty: true,
            _activation_sub: activation_sub,
        }
    }

    /// 当前模型变体（Classic / Slim）。
    pub(crate) fn variant(&self) -> SkinVariant {
        self.model
            .as_deref()
            .map_or(self.preferred_variant, PlayerModel::variant)
    }

    /// 是否开启 4× RGSS MSAA 抗锯齿。
    pub(crate) fn msaa_enabled(&self) -> bool {
        self.msaa_enabled
    }

    /// 切换 4× RGSS MSAA 抗锯齿开关并标记重绘。
    pub(crate) fn toggle_msaa(&mut self, cx: &mut Context<Self>) {
        self.msaa_enabled = !self.msaa_enabled;
        self.dirty = true;
        cx.notify();
    }

    /// 是否启用披风显示。
    pub(crate) fn cape_enabled(&self) -> bool {
        self.cape_enabled
    }

    /// 切换 Classic / Slim 模型变体并在已加载皮肤时重建局部静态网格。
    pub(crate) fn set_variant(&mut self, variant: SkinVariant, cx: &mut Context<Self>) {
        self.preferred_variant = variant;
        if let Some(tex) = self.texture.as_deref()
            && self.model.as_deref().is_none_or(|m| m.variant() != variant)
        {
            self.model = Some(Arc::new(PlayerModel::build_for_texture(variant, tex)));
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
        self.model = Some(Arc::new(PlayerModel::build_for_texture(
            next_variant,
            &texture,
        )));
        self.texture = Some(Arc::new(texture));
        self.dirty = true;
        cx.notify();
    }

    /// 清空当前展示的皮肤与模型。
    pub(crate) fn clear_skin(&mut self, cx: &mut Context<Self>) {
        self.generation = self.generation.wrapping_add(1);
        self.model = None;
        self.texture = None;
        self.dirty = true;
        cx.notify();
    }

    /// 替换当前披风纹理（传入 `None` 可清除披风）。
    pub(crate) fn set_cape(&mut self, cape: Option<CapeTexture>, cx: &mut Context<Self>) {
        self.cape = cape.map(Arc::new);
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

    /// 复位旋转视角至默认角度并清空惯性。
    pub(crate) fn reset_view(&mut self, cx: &mut Context<Self>) {
        self.yaw_rad = DEFAULT_YAW_RAD;
        self.yaw_velocity = 0.0;
        self.dirty = true;
        cx.notify();
    }

    /// 切换皮肤时注入一次方向性 3D 入场摆动冲量，经阻尼平滑回落至默认展示角。
    pub(crate) fn kick_transition(&mut self, dir: i8, cx: &mut Context<Self>) {
        if dir == 0 {
            return;
        }
        let sign = if dir > 0 { 1.0_f32 } else { -1.0_f32 };
        let offset = 0.28_f32 * sign;
        self.yaw_rad = DEFAULT_YAW_RAD + offset;
        self.yaw_velocity = -offset * INERTIA_DAMPING;
        self.last_tick_at = Instant::now();
        self.dirty = true;
        cx.notify();
    }

    /// 回收所有已替换的旧 GPU 帧纹理。
    pub(super) fn flush_stale_frames(&mut self, window: &mut Window) {
        for old_img in self.stale_frames.drain(..) {
            if let Err(err) = window.drop_image(old_img) {
                tracing::warn!(%err, "failed to drop stale SkinViewport RenderImage");
            }
        }
    }

    /// 切页离开衣柜时主动调用：立即回收 GPUI GPU 纹理并释放 CPU 帧缓冲。
    pub(crate) fn release(&mut self, window: &mut Window, _cx: &mut Context<Self>) {
        self.generation = self.generation.wrapping_add(1);
        self.is_dragging = false;
        self.yaw_velocity = 0.0;
        self.last_submit_at = None;
        self.dirty = true;
        self.flush_stale_frames(window);
        if let Some(old_bg) = self.backdrop_frame.take()
            && let Err(err) = window.drop_image(old_bg)
        {
            tracing::warn!(%err, "failed to drop SkinViewport backdrop RenderImage on page leave");
        }
        self.backdrop_key = None;
        if let Some(old_img) = self.current_frame.take()
            && let Err(err) = window.drop_image(old_img)
        {
            tracing::warn!(%err, "failed to drop SkinViewport RenderImage on page leave");
        }
        if let Some(fb) = self.fb.as_mut() {
            fb.shrink_and_clear();
        }
    }

    /// 推进一次动画与惯性时间步。
    pub(super) fn step_clock(&mut self) {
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
        self.drag_moved_px = 0.0;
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
        self.drag_moved_px += dx.abs();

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
            if self.drag_moved_px < 4.0 {
                // 轻点角色（未拖动旋转）时触发互动轻跳反馈
                self.anim.trigger_interact();
                self.yaw_velocity = 0.0;
            } else if self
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
}

impl Render for SkinViewport {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme_mode = SilexTheme::tokens(cx).mode;
        self.schedule_rasterize_if_needed(window, theme_mode, cx);

        let cursor_grab = if self.is_dragging {
            div().cursor_grabbing()
        } else {
            div().cursor_grab()
        };

        cursor_grab
            .id("skin-3d-viewport")
            .relative()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .overflow_hidden()
            .on_mouse_down(MouseButton::Left, cx.listener(Self::handle_mouse_down))
            .on_mouse_move(cx.listener(Self::handle_mouse_move))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::handle_mouse_up))
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::handle_mouse_up))
            .when_some(self.backdrop_frame.clone(), |container, bg_frame| {
                container.child(
                    div()
                        .absolute()
                        .inset_0()
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(
                            img(bg_frame)
                                .size_full()
                                .max_w(px(VIEWPORT_LOGICAL_W as f32))
                                .max_h(px(VIEWPORT_LOGICAL_H as f32))
                                .object_fit(ObjectFit::Contain),
                        ),
                )
            })
            .when_some(self.current_frame.clone(), |container, frame| {
                container.child(
                    div()
                        .relative()
                        .size_full()
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(
                            img(frame)
                                .size_full()
                                .max_w(px(VIEWPORT_LOGICAL_W as f32))
                                .max_h(px(VIEWPORT_LOGICAL_H as f32))
                                .object_fit(ObjectFit::Contain),
                        ),
                )
            })
    }
}

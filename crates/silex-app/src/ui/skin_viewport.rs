//! 3D 皮肤实时预览视口组件（`SkinViewport`）。
//!
//! 清晰度、流畅度与防泄漏约束：
//! - 始终跟随 `window.scale_factor()` 按真实 HiDPI 物理像素 1:1 渲染，彻底消除高分屏缩放模糊；
//! - 支持 4× RGSS MSAA（旋转网格覆盖率抗锯齿）与 1× 快速模式两档切换，边缘丝滑且像素贴图 100% 锐利；
//! - CPU 软光栅化完全在后台工作线程异步执行，主 UI 线程 `render()` 零阻塞（拖动窗口与角色动作全程流畅）；
//! - 窗口失焦或切页离开衣柜时立即停帧（0% CPU），并回收全部 GPUI GPU 纹理与 CPU 帧缓冲。

mod raster_task;
mod render;

use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui_kit::{Context, RenderImage, Subscription, Window};
use silex_skin::{
    AnimPlayer, ArmorTexture, CapeTexture, FrameBuffer, PlayerModel, Pose, Renderer, SkinTexture,
    SkinVariant,
};

use crate::ui::theme::SilexThemeMode;

/// 拖动旋转灵敏度（弧度 / 逻辑像素）。
pub(super) const DRAG_RAD_PER_PX: f32 = 0.012;
/// 惯性角速度指数衰减速率（每秒）。
const INERTIA_DAMPING: f32 = 8.0;
/// 低于该角速度（弧度/秒）时停止惯性滑行。
pub(super) const INERTIA_STOP_EPS: f32 = 0.04;
/// 附魔流光动画解耦更新间隔（约 24fps，避免高刷屏与交互旋转时高频推进相位）。
const GLINT_STEP_INTERVAL: Duration = Duration::from_millis(42);
/// 附魔流光双频相位精确公倍周期（对应 `pipeline.rs` 中的频率系数 `1.4 = 7/5` 与 `0.95 = 19/20`，
/// `20 * TAU` 恰分别为 `28 * TAU` 与 `19 * TAU`，取模回绕时零相位跳变）。
const GLINT_PHASE_PERIOD: f32 = 20.0 * std::f32::consts::TAU;
/// 默认角色初始展示旋转角（轻微侧身展示立体外层与厚度）。
pub(crate) const DEFAULT_YAW_RAD: f32 = -0.38;
/// 视口逻辑显示尺寸（宽度，逻辑 px；实际渲染会自动乘以 HiDPI `scale_factor`）。
pub(super) const VIEWPORT_LOGICAL_W: u32 = 420;
/// 视口逻辑显示尺寸（高度，逻辑 px；实际渲染会自动乘以 HiDPI `scale_factor`）。
pub(super) const VIEWPORT_LOGICAL_H: u32 = 540;

/// 3D 视口单个盔甲槽位已合成的纹理与附魔流光开关。
#[derive(Clone)]
pub(crate) struct ViewportArmorSlot {
    pub(crate) texture: Arc<ArmorTexture>,
    pub(crate) enchanted: bool,
}

/// 3D 视口 4 个盔甲槽位与附魔紫光流动相位状态。
#[derive(Default)]
pub(crate) struct ViewportArmorState {
    pub(crate) slots: [Option<ViewportArmorSlot>; 4],
    pub(crate) glint_phase: f32,
    pub(crate) last_glint_at: Option<Instant>,
}

impl ViewportArmorState {
    /// 是否存在任一启用附魔流光的盔甲槽位。
    pub(super) fn has_enchanted(&self) -> bool {
        self.slots.iter().flatten().any(|slot| slot.enchanted)
    }

    /// 是否穿戴了任一盔甲槽位。
    pub(super) fn has_any(&self) -> bool {
        self.slots.iter().any(Option::is_some)
    }
}

/// 3D 视口当前持有的皮肤/披风/盔甲资产与骨骼动画状态。
pub(super) struct SkinAssets {
    pub(super) model: Option<Arc<PlayerModel>>,
    pub(super) texture: Option<Arc<SkinTexture>>,
    pub(super) preferred_variant: SkinVariant,
    pub(super) cape: Option<Arc<CapeTexture>>,
    pub(super) cape_enabled: bool,
    pub(super) armor: ViewportArmorState,
    pub(super) anim: AnimPlayer,
    pub(super) current_pose: Pose,
}

impl Default for SkinAssets {
    fn default() -> Self {
        Self {
            model: None,
            texture: None,
            preferred_variant: SkinVariant::Classic,
            cape: None,
            cape_enabled: true,
            armor: ViewportArmorState::default(),
            anim: AnimPlayer::default(),
            current_pose: Pose::identity(),
        }
    }
}

/// 软光栅渲染器、帧缓冲、GPU 纹理缓存与背压/代际控制状态。
pub(super) struct RenderState {
    pub(super) renderer: Renderer,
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
    /// 是否开启 4× RGSS MSAA 抗锯齿（默认开启）。
    pub(super) msaa_enabled: bool,
    pub(super) last_submit_at: Option<Instant>,
    pub(super) dirty: bool,
}

impl Default for RenderState {
    fn default() -> Self {
        Self {
            renderer: Renderer::new(),
            fb: Some(FrameBuffer::new()),
            backdrop_frame: None,
            backdrop_key: None,
            current_frame: None,
            stale_frames: Vec::new(),
            render_in_flight: false,
            generation: 0,
            msaa_enabled: true,
            last_submit_at: None,
            dirty: true,
        }
    }
}

/// 视角拖拽旋转、聚焦推镜与惯性滑行交互状态。
pub(super) struct OrbitState {
    pub(super) yaw_rad: f32,
    pub(super) yaw_velocity: f32,
    pub(super) focus_zoom: f32,
    pub(super) is_dragging: bool,
    pub(super) drag_moved_px: f32,
    pub(super) last_drag_x: f32,
    pub(super) last_drag_at: Option<Instant>,
    pub(super) last_tick_at: Instant,
}

impl Default for OrbitState {
    fn default() -> Self {
        Self {
            yaw_rad: DEFAULT_YAW_RAD,
            yaw_velocity: 0.0,
            focus_zoom: 0.0,
            is_dragging: false,
            drag_moved_px: 0.0,
            last_drag_x: 0.0,
            last_drag_at: None,
            last_tick_at: Instant::now(),
        }
    }
}

/// 单一实时 3D 皮肤预览视口实体（后台异步光栅化，主线程零阻塞）。
pub(crate) struct SkinViewport {
    pub(super) assets: SkinAssets,
    pub(super) render: RenderState,
    pub(super) orbit: OrbitState,
    _activation_sub: Subscription,
}

impl SkinViewport {
    /// 构造默认 3D 皮肤视口（未加载皮肤时保持空态，等待导入或账号同步）。
    pub(crate) fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let activation_sub = cx.observe_window_activation(window, |this, window, cx| {
            if !window.is_window_active() {
                this.orbit.is_dragging = false;
                this.orbit.yaw_velocity = 0.0;
            } else {
                this.orbit.last_tick_at = Instant::now();
                this.render.dirty = true;
                cx.notify();
            }
        });

        Self {
            assets: SkinAssets::default(),
            render: RenderState::default(),
            orbit: OrbitState::default(),
            _activation_sub: activation_sub,
        }
    }

    /// 当前模型变体（Classic / Slim）。
    pub(crate) fn variant(&self) -> SkinVariant {
        self.assets
            .model
            .as_deref()
            .map_or(self.assets.preferred_variant, PlayerModel::variant)
    }

    /// 是否开启 4× RGSS MSAA 抗锯齿。
    pub(crate) fn msaa_enabled(&self) -> bool {
        self.render.msaa_enabled
    }

    /// 切换 4× RGSS MSAA 抗锯齿开关并标记重绘。
    pub(crate) fn toggle_msaa(&mut self, cx: &mut Context<Self>) {
        self.render.msaa_enabled = !self.render.msaa_enabled;
        self.render.dirty = true;
        cx.notify();
    }

    /// 是否启用披风显示。
    pub(crate) fn cape_enabled(&self) -> bool {
        self.assets.cape_enabled
    }

    /// 切换 Classic / Slim 模型变体并在已加载皮肤时重建局部静态网格。
    pub(crate) fn set_variant(&mut self, variant: SkinVariant, cx: &mut Context<Self>) {
        self.assets.preferred_variant = variant;
        if let Some(tex) = self.assets.texture.as_deref()
            && self
                .assets
                .model
                .as_deref()
                .is_none_or(|m| m.variant() != variant)
        {
            self.assets.model = Some(Arc::new(PlayerModel::build_for_texture(variant, tex)));
            self.render.dirty = true;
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
        self.assets.preferred_variant = next_variant;
        self.assets.model = Some(Arc::new(PlayerModel::build_for_texture(
            next_variant,
            &texture,
        )));
        self.assets.texture = Some(Arc::new(texture));
        self.render.dirty = true;
        cx.notify();
    }

    /// 清空当前展示的皮肤与模型。
    pub(crate) fn clear_skin(&mut self, cx: &mut Context<Self>) {
        self.render.generation = self.render.generation.wrapping_add(1);
        self.assets.model = None;
        self.assets.texture = None;
        self.render.dirty = true;
        cx.notify();
    }

    /// 替换当前披风纹理（传入 `None` 可清除披风）。
    pub(crate) fn set_cape(&mut self, cape: Option<CapeTexture>, cx: &mut Context<Self>) {
        self.assets.cape = cape.map(Arc::new);
        self.render.dirty = true;
        cx.notify();
    }

    /// 开关披风显示并标记重绘。
    pub(crate) fn set_cape_enabled(&mut self, enabled: bool, cx: &mut Context<Self>) {
        if self.assets.cape_enabled != enabled {
            self.assets.cape_enabled = enabled;
            self.render.dirty = true;
            cx.notify();
        }
    }

    /// 更新当前 4 个盔甲槽位的合成纹理与附魔流光状态。
    pub(crate) fn set_armor_slots(
        &mut self,
        slots: [Option<ViewportArmorSlot>; 4],
        cx: &mut Context<Self>,
    ) {
        self.assets.armor.slots = slots;
        self.render.dirty = true;
        cx.notify();
    }

    /// 设置聚焦推镜进度（`0.0` 常规视角，`1.0` 聚焦拉近视角）。
    pub(crate) fn set_focus_zoom(&mut self, zoom: f32, cx: &mut Context<Self>) {
        let clamped = zoom.clamp(0.0, 1.0);
        if (self.orbit.focus_zoom - clamped).abs() > 0.002 {
            self.orbit.focus_zoom = clamped;
            self.render.dirty = true;
            cx.notify();
        }
    }

    /// 复位旋转视角至默认角度并清空惯性。
    pub(crate) fn reset_view(&mut self, cx: &mut Context<Self>) {
        self.orbit.yaw_rad = DEFAULT_YAW_RAD;
        self.orbit.yaw_velocity = 0.0;
        self.render.dirty = true;
        cx.notify();
    }

    /// 切换皮肤时注入一次方向性 3D 入场摆动冲量，经阻尼平滑回落至默认展示角。
    pub(crate) fn kick_transition(&mut self, dir: i8, cx: &mut Context<Self>) {
        if dir == 0 {
            return;
        }
        let sign = if dir > 0 { 1.0_f32 } else { -1.0_f32 };
        let offset = 0.28_f32 * sign;
        self.orbit.yaw_rad = DEFAULT_YAW_RAD + offset;
        self.orbit.yaw_velocity = -offset * INERTIA_DAMPING;
        self.orbit.last_tick_at = Instant::now();
        self.render.dirty = true;
        cx.notify();
    }

    /// 回收所有已替换的旧 GPU 帧纹理。
    pub(super) fn flush_stale_frames(&mut self, window: &mut Window) {
        for old_img in self.render.stale_frames.drain(..) {
            if let Err(err) = window.drop_image(old_img) {
                tracing::warn!(%err, "failed to drop stale SkinViewport RenderImage");
            }
        }
    }

    /// 切页离开衣柜时主动调用：立即回收 GPUI GPU 纹理并释放 CPU 帧缓冲。
    pub(crate) fn release(&mut self, window: &mut Window, _cx: &mut Context<Self>) {
        self.render.generation = self.render.generation.wrapping_add(1);
        self.orbit.is_dragging = false;
        self.orbit.yaw_velocity = 0.0;
        self.render.last_submit_at = None;
        self.render.dirty = true;
        self.flush_stale_frames(window);
        if let Some(old_bg) = self.render.backdrop_frame.take()
            && let Err(err) = window.drop_image(old_bg)
        {
            tracing::warn!(%err, "failed to drop SkinViewport backdrop RenderImage on page leave");
        }
        self.render.backdrop_key = None;
        if let Some(old_img) = self.render.current_frame.take()
            && let Err(err) = window.drop_image(old_img)
        {
            tracing::warn!(%err, "failed to drop SkinViewport RenderImage on page leave");
        }
        if let Some(fb) = self.render.fb.as_mut() {
            fb.shrink_and_clear();
        }
    }

    /// 推进一次动画与惯性时间步。
    pub(super) fn step_clock(&mut self) {
        let now = Instant::now();
        let dt = now
            .saturating_duration_since(self.orbit.last_tick_at)
            .as_secs_f32()
            .clamp(0.0, 0.1);
        if dt <= 1e-5 {
            return;
        }
        self.orbit.last_tick_at = now;

        if !self.orbit.is_dragging && self.orbit.yaw_velocity.abs() > INERTIA_STOP_EPS {
            self.orbit.yaw_rad += self.orbit.yaw_velocity * dt;
            self.orbit.yaw_velocity *= (-INERTIA_DAMPING * dt).exp();
            if self.orbit.yaw_velocity.abs() <= INERTIA_STOP_EPS {
                self.orbit.yaw_velocity = 0.0;
            }
        }

        let is_rotating =
            self.orbit.is_dragging || self.orbit.yaw_velocity.abs() > INERTIA_STOP_EPS;
        if !is_rotating && self.assets.armor.has_enchanted() {
            // 流光帧率与渲染/旋转帧率解耦：旋转期间冻结相位，静止时按固定低频节拍平滑推进。
            match self.assets.armor.last_glint_at {
                None => {
                    self.assets.armor.last_glint_at = Some(now);
                }
                Some(prev) => {
                    let elapsed = now.saturating_duration_since(prev);
                    if elapsed >= GLINT_STEP_INTERVAL {
                        let glint_dt = elapsed.as_secs_f32().clamp(0.0, 0.25);
                        self.assets.armor.glint_phase =
                            (self.assets.armor.glint_phase + glint_dt) % GLINT_PHASE_PERIOD;
                        self.assets.armor.last_glint_at = Some(now);
                    }
                }
            }
        } else if is_rotating {
            // 旋转结束后从当前时刻重新计时，避免松手瞬间出现相位跳变。
            self.assets.armor.last_glint_at = Some(now);
        }

        self.assets.current_pose = self.assets.anim.advance(dt);
        self.render.dirty = true;
    }
}

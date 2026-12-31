//! 轻量级共享动效原语（基于 `gpui_kit::base::spring`）。
//!
//! 统一驱动导航滑块、页面切换、卡片错峰入场、弹窗/Toast 进场与进度条平滑过渡，
//! 所有弹簧均自动尊重系统“减弱动态效果”设置且中断友好。

use std::time::{Duration, Instant};

use gpui_kit::base::{Spring, spring};
use gpui_kit::{App, ElementId, Pixels, SharedString, Window, px};

/// 通用入场状态（记录首次触发时间与上一个键值）。
struct RevealTrigger<K> {
    last_key: K,
    started_at: Instant,
    reset_epoch: u64,
}

/// 弹性入场动效参数（延迟、初始位移与响应时长）。
#[derive(Debug, Clone, Copy)]
pub(crate) struct EntranceMotion {
    pub(crate) delay_ms: u64,
    pub(crate) offset_px: f32,
    pub(crate) response_ms: u64,
}

impl EntranceMotion {
    /// 构造无延迟的常规入场动效参数。
    pub(crate) const fn new(offset_px: f32, response_ms: u64) -> Self {
        Self {
            delay_ms: 0,
            offset_px,
            response_ms,
        }
    }

    /// 附加错峰延迟（毫秒）。
    pub(crate) const fn with_delay(mut self, delay_ms: u64) -> Self {
        self.delay_ms = delay_ms;
        self
    }
}

/// 瀑布流列表行错峰入场参数（步进延迟与初始位移）。
#[derive(Debug, Clone, Copy)]
pub(crate) struct CascadeMotion {
    pub(crate) step_ms: u64,
    pub(crate) offset_px: f32,
}

impl CascadeMotion {
    /// 构造瀑布流错峰入场参数。
    pub(crate) const fn new(step_ms: u64, offset_px: f32) -> Self {
        Self { step_ms, offset_px }
    }
}

/// 当 `key` 变化（或首次挂载）时返回从 `0.0 -> 1.0` 的弹性进度，并支持 `delay_ms` 错峰延迟。
///
/// 返回 `(opacity, offset_px)`，适合做轻微淡入 + 位移入场。
pub(crate) fn keyed_entrance<K: PartialEq + Clone + 'static>(
    id: impl Into<ElementId>,
    key: K,
    motion: EntranceMotion,
    window: &mut Window,
    cx: &mut App,
) -> (f32, Pixels) {
    let EntranceMotion {
        delay_ms,
        offset_px,
        response_ms,
    } = motion;
    let el_id: ElementId = id.into();
    let now = Instant::now();
    let trigger_key: SharedString = format!("motion-trigger-{el_id:?}").into();
    let state = window.use_keyed_state(trigger_key, cx, |_, _| RevealTrigger {
        last_key: key.clone(),
        started_at: now,
        reset_epoch: 0,
    });

    let elapsed = {
        let mut s = state.read(cx);
        let needs_reset = s.last_key != key;
        let _ = s;
        if needs_reset {
            state.update(cx, |s, _| {
                s.last_key = key;
                s.started_at = now;
                s.reset_epoch = s.reset_epoch.wrapping_add(1);
            });
            Duration::ZERO
        } else {
            s = state.read(cx);
            now.saturating_duration_since(s.started_at)
        }
    };

    let epoch = state.read(cx).reset_epoch;
    let delay = Duration::from_millis(delay_ms);
    let target = if elapsed >= delay {
        1.0_f32
    } else {
        window.request_animation_frame();
        0.0_f32
    };

    let spring_id: SharedString = format!("motion-spring-{el_id:?}-{epoch}").into();
    let progress = spring(
        spring_id,
        target,
        Spring::new(Duration::from_millis(response_ms)).with_damping(0.86),
        window,
        cx,
    )
    .clamp(0.0, 1.0);

    let opacity = progress;
    let offset = px(offset_px * (1.0 - progress));
    (opacity, offset)
}

/// 首次挂载时触发的弹性入场，适合弹窗、气泡菜单、Toast 等条件渲染的浮层。
pub(crate) fn mount_entrance(
    id: impl Into<ElementId>,
    offset_px: f32,
    response_ms: u64,
    window: &mut Window,
    cx: &mut App,
) -> (f32, Pixels) {
    let el_id: ElementId = id.into();
    let flag_key: SharedString = format!("motion-mount-{el_id:?}").into();
    let mounted = window.use_keyed_state(flag_key, cx, |_, _| false);
    let is_settled = *mounted.read(cx);
    if !is_settled {
        mounted.update(cx, |v, _| *v = true);
        window.request_animation_frame();
    }
    let target = if is_settled { 1.0_f32 } else { 0.0_f32 };
    let spring_id: SharedString = format!("motion-mount-sp-{el_id:?}").into();
    let progress = spring(
        spring_id,
        target,
        Spring::new(Duration::from_millis(response_ms)).with_damping(0.82),
        window,
        cx,
    )
    .clamp(0.0, 1.0);

    (progress, px(offset_px * (1.0 - progress)))
}

/// 网格或列表第 `index` 项的错峰入场（步长自动限制在最多 8 项，避免长列表拖沓）。
pub(crate) fn stagger_entrance(
    prefix: &'static str,
    index: usize,
    step_ms: u64,
    offset_px: f32,
    window: &mut Window,
    cx: &mut App,
) -> (f32, Pixels) {
    let capped_idx = index.min(8) as u64;
    let delay = Duration::from_millis(capped_idx * step_ms);
    let now = Instant::now();
    let start_key: SharedString = format!("motion-stagger-start-{prefix}-{index}").into();
    let started_at = *window.use_keyed_state(start_key, cx, |_, _| now).read(cx);
    let elapsed = now.saturating_duration_since(started_at);

    let target = if elapsed >= delay {
        1.0_f32
    } else {
        window.request_animation_frame();
        0.0_f32
    };
    let spring_id: SharedString = format!("motion-stagger-sp-{prefix}-{index}").into();
    let progress = spring(
        spring_id,
        target,
        Spring::new(Duration::from_millis(280)).with_damping(0.84),
        window,
        cx,
    )
    .clamp(0.0, 1.0);

    (progress, px(offset_px * (1.0 - progress)))
}

/// 平滑插值归一化比例（0.0–1.0），用于进度条与三段式内存条。
pub(crate) fn smooth_ratio(
    id: impl Into<ElementId>,
    target: f32,
    window: &mut Window,
    cx: &mut App,
) -> f32 {
    let el_id: ElementId = id.into();
    spring(
        el_id,
        target.clamp(0.0, 1.0),
        Spring::new(Duration::from_millis(260)).with_damping(0.92),
        window,
        cx,
    )
    .clamp(0.0, 1.0)
}

/// 手风琴/抽屉展开折叠的弹性进度（0.0 完全收起 -> 1.0 完全展开）。
///
/// 使用稍柔的临界阻尼弹簧，确保展开与收起双向顺滑且可随时中断反转。
pub(crate) fn accordion_progress(
    id: impl Into<ElementId>,
    is_open: bool,
    window: &mut Window,
    cx: &mut App,
) -> f32 {
    let el_id: ElementId = id.into();
    let target = if is_open { 1.0_f32 } else { 0.0_f32 };
    spring(
        el_id,
        target,
        Spring::new(Duration::from_millis(320)).with_damping(0.84),
        window,
        cx,
    )
    .clamp(0.0, 1.0)
}

/// 当展开键发生变化时触发的列表行错峰瀑布流入场（最多错峰前 10 项）。
///
/// 返回 `(opacity, offset_px)`，适合展开抽屉内的版本列表项。
pub(crate) fn cascade_row_entrance<K: PartialEq + Clone + 'static>(
    prefix: &'static str,
    key: K,
    index: usize,
    motion: CascadeMotion,
    window: &mut Window,
    cx: &mut App,
) -> (f32, Pixels) {
    cascade_row_entrance_with_id((prefix, index), key, index, motion, window, cx)
}

/// 带自定义全局唯一 ID 的错峰瀑布流入场（用于同时展开多个手风琴分组时避免行索引冲突）。
pub(crate) fn cascade_row_entrance_with_id<K: PartialEq + Clone + 'static>(
    id: impl Into<ElementId>,
    key: K,
    stagger_index: usize,
    motion: CascadeMotion,
    window: &mut Window,
    cx: &mut App,
) -> (f32, Pixels) {
    let capped_idx = stagger_index.min(10) as u64;
    keyed_entrance(
        id,
        key,
        EntranceMotion::new(motion.offset_px, 290).with_delay(capped_idx * motion.step_ms),
        window,
        cx,
    )
}

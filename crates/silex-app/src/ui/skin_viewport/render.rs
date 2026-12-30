//! 3D 皮肤实时预览视口的交互事件处理与 GPUI `Render` 实现。

use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Context, InteractiveElement, IntoElement, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, ObjectFit, ParentElement, Render, Styled, StyledImage as _, Window, div, img, px,
};

use super::{DRAG_RAD_PER_PX, SkinViewport, VIEWPORT_LOGICAL_H, VIEWPORT_LOGICAL_W};
use crate::ui::theme::SilexTheme;

impl SkinViewport {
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
            .when_some(
                self.backdrop_frame.as_ref().map(Arc::clone),
                |container, bg_frame| {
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
                },
            )
            .when_some(
                self.current_frame.as_ref().map(Arc::clone),
                |container, frame| {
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
                },
            )
    }
}

//! 3D 皮肤衣柜舞台导航交互（含长按加速快翻与动感冲量）及原地重命名逻辑。

use std::time::{Duration, Instant};

use gpui_kit::{Context, Focusable as _, Window};
use uuid::Uuid;

use super::WardrobePage;

/// 长按触发连续快翻的初始阈值（毫秒）。
const NAV_HOLD_INITIAL_DELAY_MS: u64 = 280;
/// 长按前段步进间隔（毫秒）。
const NAV_HOLD_NORMAL_INTERVAL_MS: u64 = 150;
/// 长按加速段步进间隔（毫秒，连续翻过 5 个后进入高速段）。
const NAV_HOLD_FAST_INTERVAL_MS: u64 = 85;
/// 进入高速快翻的连续步数阈值。
const NAV_HOLD_ACCEL_STEPS: u32 = 5;
/// 单次点击或步进时按钮按压物理回弹视觉保持时长（毫秒）。
const NAV_PRESS_FLASH_MS: u64 = 135;

impl WardrobePage {
    /// 返回当前选中的皮肤在全局列表中的索引。
    pub(super) fn active_index(&self) -> Option<usize> {
        if self.library.skins.is_empty() {
            return None;
        }
        self.library
            .selected_id
            .and_then(|id| self.library.skins.iter().position(|s| s.id == id))
            .or(Some(0))
    }

    /// 触发一次方向性舞台滑动弹簧与 3D 角色入场摆动动效。
    pub(super) fn trigger_slide_motion(&mut self, dir: i8, cx: &mut Context<Self>) {
        if dir == 0 {
            return;
        }
        self.carousel.slide_epoch = self.carousel.slide_epoch.wrapping_add(1);
        self.carousel.slide_dir = dir;
        self.carousel.nav_press_flash = Some((
            dir,
            Instant::now() + Duration::from_millis(NAV_PRESS_FLASH_MS),
        ));
        self.viewport
            .update(cx, |vp, cx| vp.kick_transition(dir, cx));
    }

    /// 选中指定皮肤并在 C 位实时 3D 视口预览（自动计算方向并触发平滑动效）。
    pub(super) fn select_skin(&mut self, skin_id: Uuid, cx: &mut Context<Self>) {
        self.stop_nav_hold(cx);
        self.rename.target_skin_id = None;
        if self.library.selected_id == Some(skin_id) {
            return;
        }
        let prev_idx = self.active_index();
        let next_idx = self.library.skins.iter().position(|s| s.id == skin_id);
        let dir = match (prev_idx, next_idx) {
            (Some(a), Some(b)) if b > a => 1,
            (Some(a), Some(b)) if b < a => -1,
            _ => 0,
        };

        self.library.selected_id = Some(skin_id);
        self.apply_skin_to_viewport(skin_id, cx);
        self.trigger_slide_motion(dir, cx);
        cx.notify();
    }

    /// 按线性边界向指定方向步进一个槽位（`dir = -1` 向左，`1` 向右），并立即更新 C 位实时 3D 视口与动效。
    pub(super) fn step_selection(&mut self, dir: i8, cx: &mut Context<Self>) -> bool {
        self.rename.target_skin_id = None;
        let Some(curr) = self.active_index() else {
            return false;
        };
        let next = if dir < 0 {
            curr.checked_sub(1)
        } else if dir > 0 && curr + 1 < self.library.skins.len() {
            Some(curr + 1)
        } else {
            None
        };

        let Some(next_idx) = next else {
            return false;
        };

        let next_id = self.library.skins[next_idx].id;
        self.library.selected_id = Some(next_id);
        self.apply_skin_to_viewport(next_id, cx);
        self.trigger_slide_motion(dir, cx);
        cx.notify();
        true
    }

    /// 按下左/右切换箭头时触发：立即单步切换，若持续按住则自动进入两段加速快翻。
    pub(super) fn start_nav_hold(&mut self, dir: i8, cx: &mut Context<Self>) {
        let moved = self.step_selection(dir, cx);
        if !moved {
            return;
        }

        self.carousel.nav_hold_epoch = self.carousel.nav_hold_epoch.wrapping_add(1);
        let epoch = self.carousel.nav_hold_epoch;
        self.carousel.nav_hold_dir = Some(dir);

        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(NAV_HOLD_INITIAL_DELAY_MS))
                .await;

            let mut steps_taken = 0_u32;
            loop {
                let keep_going = this
                    .update(cx, |page, cx| {
                        if page.carousel.nav_hold_epoch != epoch
                            || page.carousel.nav_hold_dir != Some(dir)
                        {
                            return false;
                        }
                        let stepped = page.step_selection(dir, cx);
                        if !stepped {
                            page.carousel.nav_hold_dir = None;
                            cx.notify();
                            return false;
                        }
                        true
                    })
                    .unwrap_or(false);

                if !keep_going {
                    break;
                }

                steps_taken = steps_taken.saturating_add(1);
                let interval = if steps_taken >= NAV_HOLD_ACCEL_STEPS {
                    NAV_HOLD_FAST_INTERVAL_MS
                } else {
                    NAV_HOLD_NORMAL_INTERVAL_MS
                };
                cx.background_executor()
                    .timer(Duration::from_millis(interval))
                    .await;
            }
        })
        .detach();
    }

    /// 松开左/右切换箭头（或离开页面）时停止快翻。
    pub(super) fn stop_nav_hold(&mut self, cx: &mut Context<Self>) {
        if self.carousel.nav_hold_dir.is_none() {
            return;
        }
        self.carousel.nav_hold_epoch = self.carousel.nav_hold_epoch.wrapping_add(1);
        self.carousel.nav_hold_dir = None;
        cx.notify();
    }

    /// 双击 C 位皮肤名称进入原地编辑模式并自动聚焦输入框。
    pub(super) fn begin_rename(
        &mut self,
        skin_id: Uuid,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(current_name) = self
            .library
            .skins
            .iter()
            .find(|s| s.id == skin_id)
            .map(|s| s.name.clone())
        else {
            return;
        };

        self.stop_nav_hold(cx);
        self.rename.target_skin_id = Some(skin_id);
        self.rename.input.update(cx, |input, cx| {
            input.set_value(current_name, window, cx);
            input.focus_handle(cx).focus(window, cx);
        });
        cx.notify();
    }

    /// 提交当前原地编辑的皮肤名称并写回本地皮肤库索引。
    pub(super) fn commit_rename(&mut self, cx: &mut Context<Self>) {
        let Some(skin_id) = self.rename.target_skin_id.take() else {
            return;
        };
        let raw_name = self.rename.input.read(cx).value().trim().to_string();
        if raw_name.is_empty() {
            cx.notify();
            return;
        }

        if let Some(store) = self.library.store.as_ref() {
            match store.rename_skin(skin_id, raw_name) {
                Ok(Some(updated)) => {
                    if let Some(skin) = self.library.skins.iter_mut().find(|s| s.id == skin_id) {
                        skin.name = updated.name;
                    }
                }
                Ok(None) => {}
                Err(err) => {
                    tracing::warn!(%err, %skin_id, "failed to rename skin");
                }
            }
        }
        cx.notify();
    }
}

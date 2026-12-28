//! 3D 皮肤衣柜本地皮肤库操作、舞台导航（含长按加速快翻与动感冲量）、原地重命名与后台 WebP 快照调度。

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui_kit::{Context, Focusable as _, PathPromptOptions, Window};
use rust_i18n::t;
use silex_core::skin::{SavedSkin, SkinModelVariant};
use silex_skin::{SkinVariant, SnapshotConfig};
use uuid::Uuid;

use super::WardrobePage;
use crate::infra::runtime::TokioRuntime;
use crate::state::{AppState, ToastKind};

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
        if self.skins.is_empty() {
            return None;
        }
        self.selected_id
            .and_then(|id| self.skins.iter().position(|s| s.id == id))
            .or(Some(0))
    }

    /// 触发一次方向性舞台滑动弹簧与 3D 角色入场摆动动效。
    fn trigger_slide_motion(&mut self, dir: i8, cx: &mut Context<Self>) {
        if dir == 0 {
            return;
        }
        self.slide_epoch = self.slide_epoch.wrapping_add(1);
        self.slide_dir = dir;
        self.nav_press_flash = Some((
            dir,
            Instant::now() + Duration::from_millis(NAV_PRESS_FLASH_MS),
        ));
        self.viewport
            .update(cx, |vp, cx| vp.kick_transition(dir, cx));
    }

    /// 选中指定皮肤并在 C 位实时 3D 视口预览（自动计算方向并触发平滑动效）。
    pub(super) fn select_skin(&mut self, skin_id: Uuid, cx: &mut Context<Self>) {
        self.stop_nav_hold(cx);
        self.renaming_skin_id = None;
        if self.selected_id == Some(skin_id) {
            return;
        }
        let prev_idx = self.active_index();
        let next_idx = self.skins.iter().position(|s| s.id == skin_id);
        let dir = match (prev_idx, next_idx) {
            (Some(a), Some(b)) if b > a => 1,
            (Some(a), Some(b)) if b < a => -1,
            _ => 0,
        };

        self.selected_id = Some(skin_id);
        self.apply_skin_to_viewport(skin_id, cx);
        self.trigger_slide_motion(dir, cx);
        cx.notify();
    }

    /// 按线性边界向指定方向步进一个槽位（`dir = -1` 向左，`1` 向右），并立即更新 C 位实时 3D 视口与动效。
    pub(super) fn step_selection(&mut self, dir: i8, cx: &mut Context<Self>) -> bool {
        self.renaming_skin_id = None;
        let Some(curr) = self.active_index() else {
            return false;
        };
        let next = if dir < 0 {
            curr.checked_sub(1)
        } else if dir > 0 && curr + 1 < self.skins.len() {
            Some(curr + 1)
        } else {
            None
        };

        let Some(next_idx) = next else {
            return false;
        };

        let next_id = self.skins[next_idx].id;
        self.selected_id = Some(next_id);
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

        self.nav_hold_epoch = self.nav_hold_epoch.wrapping_add(1);
        let epoch = self.nav_hold_epoch;
        self.nav_hold_dir = Some(dir);

        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(NAV_HOLD_INITIAL_DELAY_MS))
                .await;

            let mut steps_taken = 0_u32;
            loop {
                let keep_going = this
                    .update(cx, |page, cx| {
                        if page.nav_hold_epoch != epoch || page.nav_hold_dir != Some(dir) {
                            return false;
                        }
                        let stepped = page.step_selection(dir, cx);
                        if !stepped {
                            page.nav_hold_dir = None;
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
        if self.nav_hold_dir.is_none() {
            return;
        }
        self.nav_hold_epoch = self.nav_hold_epoch.wrapping_add(1);
        self.nav_hold_dir = None;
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
            .skins
            .iter()
            .find(|s| s.id == skin_id)
            .map(|s| s.name.clone())
        else {
            return;
        };

        self.stop_nav_hold(cx);
        self.renaming_skin_id = Some(skin_id);
        self.rename_input.update(cx, |input, cx| {
            input.set_value(current_name, window, cx);
            input.focus_handle(cx).focus(window, cx);
        });
        cx.notify();
    }

    /// 提交当前原地编辑的皮肤名称并写回本地皮肤库索引。
    pub(super) fn commit_rename(&mut self, cx: &mut Context<Self>) {
        let Some(skin_id) = self.renaming_skin_id.take() else {
            return;
        };
        let raw_name = self.rename_input.read(cx).value().trim().to_string();
        if raw_name.is_empty() {
            cx.notify();
            return;
        }

        if let Some(store) = self.store.as_ref() {
            match store.rename_skin(skin_id, raw_name) {
                Ok(Some(updated)) => {
                    if let Some(skin) = self.skins.iter_mut().find(|s| s.id == skin_id) {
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

    /// 删除指定自定义皮肤并就近定位到相邻皮肤。
    pub(super) fn delete_skin(&mut self, skin_id: Uuid, cx: &mut Context<Self>) {
        self.stop_nav_hold(cx);
        if self.renaming_skin_id == Some(skin_id) {
            self.renaming_skin_id = None;
        }
        let Some(store) = self.store.as_ref() else {
            return;
        };
        let old_idx = self.skins.iter().position(|s| s.id == skin_id).unwrap_or(0);
        match store.delete_skin(skin_id) {
            Ok(true) => {
                self.skins.retain(|s| s.id != skin_id);
                if self.selected_id == Some(skin_id) {
                    if self.skins.is_empty() {
                        self.selected_id = None;
                        self.viewport.update(cx, |vp, cx| vp.clear_skin(cx));
                    } else {
                        let next_idx = old_idx.min(self.skins.len() - 1);
                        let next_id = self.skins[next_idx].id;
                        self.selected_id = Some(next_id);
                        self.apply_skin_to_viewport(next_id, cx);
                    }
                }
                self.clear_offline_skin_if_bound(skin_id, cx);
                self.cleanup_orphaned_previews_in_background(cx);
                AppState::push_toast(
                    cx,
                    ToastKind::Info,
                    t!("wardrobe.toast_deleted").to_string(),
                );
                cx.notify();
            }
            Ok(false) => {}
            Err(err) => {
                AppState::push_toast(
                    cx,
                    ToastKind::Error,
                    format!("{}: {err}", t!("wardrobe.toast_delete_failed")),
                );
            }
        }
    }

    /// 切换当前选中皮肤的 Classic / Slim 模型变体，并持久化与更新对应 WebP 缩略图。
    pub(super) fn set_active_variant(&mut self, variant: SkinVariant, cx: &mut Context<Self>) {
        self.viewport
            .update(cx, |vp, cx| vp.set_variant(variant, cx));

        let Some(active_id) = self.selected_id else {
            return;
        };
        let core_variant = SkinModelVariant::from(variant);

        if let Some(skin) = self.skins.iter_mut().find(|s| s.id == active_id) {
            if skin.variant == core_variant {
                return;
            }
            skin.variant = core_variant;
        }

        if let Some(store) = self.store.as_ref() {
            let _ = store.set_variant(active_id, core_variant);
        }

        self.schedule_missing_previews(cx);
        cx.notify();
    }

    /// 打开系统文件选择器以导入一个或多个 `.png` 皮肤文件。
    pub(super) fn open_import_picker(&mut self, cx: &mut Context<Self>) {
        self.stop_nav_hold(cx);
        let receiver = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: None,
        });
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(Some(paths))) = receiver.await
                && !paths.is_empty()
            {
                let _ = this.update(cx, |page, cx| {
                    page.import_external_paths(&paths, cx);
                });
            }
        })
        .detach();
    }

    /// 导入从文件选择器或系统拖放传入的皮肤文件列表。
    pub(super) fn import_external_paths(&mut self, paths: &[PathBuf], cx: &mut Context<Self>) {
        self.stop_nav_hold(cx);
        let Some(store) = self.store.clone() else {
            AppState::push_toast(
                cx,
                ToastKind::Error,
                t!("wardrobe.toast_storage_unavailable").to_string(),
            );
            return;
        };

        let png_paths: Vec<&PathBuf> = paths
            .iter()
            .filter(|p| {
                p.extension()
                    .and_then(|ext| ext.to_str())
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("png"))
            })
            .collect();

        if png_paths.is_empty() {
            AppState::push_toast(
                cx,
                ToastKind::Warning,
                t!("wardrobe.toast_only_png").to_string(),
            );
            return;
        }

        let default_variant = SkinModelVariant::from(self.viewport.read(cx).variant());
        let mut imported_count = 0_usize;
        let mut dedup_count = 0_usize;
        let mut failed_count = 0_usize;
        let mut first_target_id: Option<Uuid> = None;

        for path in png_paths {
            match store.import_png_file(path, default_variant) {
                Ok(outcome) => {
                    if first_target_id.is_none() {
                        first_target_id = Some(outcome.skin.id);
                    }
                    if outcome.deduplicated {
                        dedup_count = dedup_count.saturating_add(1);
                    } else {
                        imported_count = imported_count.saturating_add(1);
                    }
                }
                Err(_) => {
                    failed_count = failed_count.saturating_add(1);
                }
            }
        }

        if let Ok(reloaded) = store.load_skins() {
            self.skins = reloaded;
        }

        if let Some(target_id) = first_target_id {
            self.selected_id = Some(target_id);
            self.apply_skin_to_viewport(target_id, cx);
            self.trigger_slide_motion(-1, cx);
        }

        self.schedule_missing_previews(cx);

        if imported_count > 0 {
            let msg = format!(
                "{} ({imported_count})",
                t!("wardrobe.toast_imported_success")
            );
            AppState::push_toast(cx, ToastKind::Success, msg);
        } else if dedup_count > 0 {
            AppState::push_toast(
                cx,
                ToastKind::Info,
                t!("wardrobe.toast_already_exists").to_string(),
            );
        }

        if failed_count > 0 {
            AppState::push_toast(
                cx,
                ToastKind::Warning,
                t!("wardrobe.toast_import_invalid").to_string(),
            );
        }

        cx.notify();
    }

    pub(super) fn apply_skin_to_viewport(&mut self, skin_id: Uuid, cx: &mut Context<Self>) {
        let Some(skin) = self.skins.iter().find(|s| s.id == skin_id).cloned() else {
            return;
        };
        let Some(store) = self.store.as_ref() else {
            return;
        };
        match store.load_texture(&skin) {
            Ok(texture) => {
                let variant = SkinVariant::from(skin.variant);
                self.viewport
                    .update(cx, |vp, cx| vp.set_skin(texture, Some(variant), cx));
            }
            Err(err) => {
                tracing::warn!(%err, skin_id = %skin.id, "failed to load skin texture");
                self.viewport.update(cx, |vp, cx| vp.clear_skin(cx));
            }
        }
    }

    /// 扫描皮肤列表：已命中磁盘 `.webp` 缓存的立即挂载，未命中的通过限流后台队列异步生成。
    pub(super) fn schedule_missing_previews(&mut self, cx: &mut Context<Self>) {
        let (Some(store), Some(cache)) = (self.store.clone(), self.preview_cache.clone()) else {
            return;
        };

        let mut pending: Vec<SavedSkin> = Vec::new();
        for skin in &self.skins {
            let key = skin.preview_cache_key();
            if self.preview_paths.contains_key(&key) || self.in_flight_keys.contains(&key) {
                continue;
            }
            if let Some(existing_path) = cache.get_cached(skin) {
                self.preview_paths.insert(key, existing_path);
            } else {
                self.in_flight_keys.insert(key);
                pending.push(skin.clone());
            }
        }

        for skin in pending {
            let key = skin.preview_cache_key();
            let store = store.clone();
            let cache = cache.clone();
            let semaphore = Arc::clone(&self.render_semaphore);

            let Some(bg_task) = TokioRuntime::spawn(cx, async move {
                let Ok(_permit) = semaphore.acquire_owned().await else {
                    return None;
                };
                tokio::task::spawn_blocking(move || {
                    cache
                        .ensure_preview(&store, &skin, &SnapshotConfig::default())
                        .ok()
                })
                .await
                .ok()
                .flatten()
            }) else {
                self.in_flight_keys.remove(&key);
                continue;
            };

            cx.spawn(async move |this, cx| {
                let generated_path = bg_task.await.ok().flatten();
                let _ = this.update(cx, |page, cx| {
                    page.in_flight_keys.remove(&key);
                    if let Some(path) = generated_path {
                        page.preview_paths.insert(key, path);
                        cx.notify();
                    }
                });
            })
            .detach();
        }
    }

    pub(super) fn cleanup_orphaned_previews_in_background(&self, cx: &mut Context<Self>) {
        let Some(cache) = self.preview_cache.clone() else {
            return;
        };
        let valid_skins = self.skins.clone();
        if let Some(task) = TokioRuntime::spawn(cx, async move {
            let _ = tokio::task::spawn_blocking(move || cache.cleanup_orphaned(&valid_skins)).await;
        }) {
            task.detach();
        }
    }
}

//! 3D 皮肤衣柜本地皮肤库增删改查、导入处理与后台 WebP 快照调度。

use std::path::PathBuf;
use std::sync::Arc;

use gpui_kit::{Context, PathPromptOptions};
use rust_i18n::t;
use silex_core::skin::{SavedSkin, SkinModelVariant};
use silex_skin::{SkinVariant, SnapshotConfig};
use uuid::Uuid;

use super::WardrobePage;
use crate::app::{AppState, ToastKind};
use crate::infra::runtime::TokioRuntime;
use crate::ui::skin_viewport::SkinViewport;

impl WardrobePage {
    /// 删除指定自定义皮肤并就近定位到相邻皮肤。
    pub(super) fn delete_skin(&mut self, skin_id: Uuid, cx: &mut Context<Self>) {
        self.stop_nav_hold(cx);
        if self.rename.target_skin_id == Some(skin_id) {
            self.rename.target_skin_id = None;
        }
        let Some(store) = self.library.store.as_ref() else {
            return;
        };
        let old_idx = self
            .library
            .skins
            .iter()
            .position(|s| s.id == skin_id)
            .unwrap_or(0);
        match store.delete_skin(skin_id) {
            Ok(true) => {
                self.library.skins.retain(|s| s.id != skin_id);
                if self.library.selected_id == Some(skin_id) {
                    if self.library.skins.is_empty() {
                        self.library.selected_id = None;
                        self.armor.panel_open = false;
                        self.viewport.update(cx, SkinViewport::clear_skin);
                        self.load_armor_for_selected_skin(cx);
                    } else {
                        let next_idx = old_idx.min(self.library.skins.len() - 1);
                        let next_id = self.library.skins[next_idx].id;
                        self.library.selected_id = Some(next_id);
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

        let Some(active_id) = self.library.selected_id else {
            return;
        };
        let core_variant = SkinModelVariant::from(variant);

        if let Some(skin) = self.library.skins.iter_mut().find(|s| s.id == active_id) {
            if skin.variant == core_variant {
                return;
            }
            skin.variant = core_variant;
        }

        if let Some(store) = self.library.store.as_ref()
            && let Err(err) = store.set_variant(active_id, core_variant)
        {
            tracing::warn!(%active_id, error = %err, "持久化皮肤模型变体失败");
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
                drop(this.update(cx, |page, cx| {
                    page.import_external_paths(&paths, cx);
                }));
            }
        })
        .detach();
    }

    /// 导入从文件选择器或系统拖放传入的皮肤文件列表。
    pub(super) fn import_external_paths(&mut self, paths: &[PathBuf], cx: &mut Context<Self>) {
        self.stop_nav_hold(cx);
        let Some(store) = self.library.store.clone() else {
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

        let mut imported_count = 0_usize;
        let mut dedup_count = 0_usize;
        let mut failed_count = 0_usize;
        let mut first_target_id: Option<Uuid> = None;

        for path in png_paths {
            match store.import_png_file_auto(path) {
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
            self.library.skins = reloaded;
        }

        if let Some(target_id) = first_target_id {
            self.library.selected_id = Some(target_id);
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

    /// 加载指定皮肤纹理并同步至中央 3D 视口。
    pub(super) fn apply_skin_to_viewport(&mut self, skin_id: Uuid, cx: &mut Context<Self>) {
        let Some(skin) = self.library.skins.iter().find(|s| s.id == skin_id) else {
            self.viewport.update(cx, SkinViewport::clear_skin);
            self.load_armor_for_selected_skin(cx);
            return;
        };
        let Some(store) = self.library.store.as_ref() else {
            return;
        };
        let variant = SkinVariant::from(skin.variant);
        match store.load_texture(skin) {
            Ok(texture) => {
                self.viewport
                    .update(cx, |vp, cx| vp.set_skin(texture, Some(variant), cx));
            }
            Err(err) => {
                tracing::warn!(%err, skin_id = %skin.id, "failed to load skin texture");
                self.viewport.update(cx, SkinViewport::clear_skin);
            }
        }
        self.load_armor_for_selected_skin(cx);
    }

    /// 扫描皮肤列表：已命中磁盘 `.webp` 缓存的立即挂载，未命中的通过限流后台队列异步生成。
    ///
    /// 若皮肤保存了盔甲穿搭且本地盔甲资产目录尚未就绪，会先触发后台加载目录，
    /// 待目录就绪后再按完整盔甲叠加层生成快照，避免误写无盔甲占位图到带盔甲缓存键中。
    pub(super) fn schedule_missing_previews(&mut self, cx: &mut Context<Self>) {
        let (Some(_), Some(cache)) = (
            self.library.store.as_ref(),
            self.library.preview_cache.as_ref(),
        ) else {
            return;
        };

        let armor_catalog = self.armor.catalog().cloned();
        let catalog_unavailable = matches!(
            self.armor.catalog_state,
            super::armor::ArmorCatalogLoadState::Unavailable
        );
        let mut need_armor_catalog = false;

        let mut pending: Vec<SavedSkin> = Vec::new();
        for skin in &self.library.skins {
            let key = skin.preview_cache_key();
            if self.library.preview_paths.contains_key(&key)
                || self.library.in_flight_keys.contains(&key)
            {
                continue;
            }
            if let Some(existing_path) = cache.get_cached(skin) {
                self.library.preview_paths.insert(key, existing_path);
            } else if skin.has_armor_loadout() && armor_catalog.is_none() && !catalog_unavailable {
                need_armor_catalog = true;
            } else {
                self.library.in_flight_keys.insert(key);
                pending.push(skin.clone());
            }
        }

        if need_armor_catalog {
            self.ensure_armor_catalog_loaded(false, cx);
        }

        if pending.is_empty() {
            return;
        }
        let (Some(store), Some(cache)) = (
            self.library.store.as_ref(),
            self.library.preview_cache.as_ref(),
        ) else {
            return;
        };
        let store_ref = store.clone();
        let cache_ref = cache.clone();

        for skin in pending {
            let key = skin.preview_cache_key();
            let store = store_ref.clone();
            let cache = cache_ref.clone();
            let catalog = armor_catalog.clone();
            let semaphore = Arc::clone(&self.library.render_semaphore);

            let Some(bg_task) = TokioRuntime::spawn(cx, async move {
                let Ok(_permit) = semaphore.acquire_owned().await else {
                    return None;
                };
                tokio::task::spawn_blocking(move || {
                    cache
                        .ensure_preview_with_catalog(
                            &store,
                            &skin,
                            catalog.as_deref(),
                            &SnapshotConfig::default(),
                        )
                        .ok()
                })
                .await
                .ok()
                .flatten()
            }) else {
                self.library.in_flight_keys.remove(&key);
                continue;
            };

            cx.spawn(async move |this, cx| {
                let generated_path = bg_task.await.ok().flatten();
                drop(this.update(cx, |page, cx| {
                    page.library.in_flight_keys.remove(&key);
                    if let Some(path) = generated_path {
                        page.library.preview_paths.insert(key, path);
                        cx.notify();
                    }
                }));
            })
            .detach();
        }
    }

    /// 后台清理不再被皮肤库引用的孤立 `.webp` 缩略图文件。
    pub(super) fn cleanup_orphaned_previews_in_background(&self, cx: &mut Context<Self>) {
        let Some(cache) = self.library.preview_cache.clone() else {
            return;
        };
        let valid_skins = self.library.skins.clone();
        if let Some(task) = TokioRuntime::spawn(cx, async move {
            drop(tokio::task::spawn_blocking(move || cache.cleanup_orphaned(&valid_skins)).await);
        }) {
            task.detach();
        }
    }
}

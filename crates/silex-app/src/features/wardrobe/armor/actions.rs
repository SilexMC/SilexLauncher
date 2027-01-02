//! 3D 皮肤衣柜盔甲面板交互动作、资产目录加载与穿搭持久化。

use std::sync::Arc;
use std::time::Duration;

use gpui_kit::{Context, Window};
use silex_core::skin::{SavedArmorLoadout, SavedArmorSlot, load_or_extract_armor_catalog};
use silex_skin::ArmorSlot;

/// 连续点选盔甲、染料或纹饰时的磁盘持久化防抖间隔，避免高频写盘拖慢 UI。
const ARMOR_PERSIST_DEBOUNCE: Duration = Duration::from_millis(120);

use super::{ArmorCatalogLoadState, ArmorPanelTab, ArmorSlotSelection, slot_index};
use crate::app::AppState;
use crate::features::wardrobe::WardrobePage;

impl WardrobePage {
    /// 切换左侧外观工作台的展开状态（每次打开默认回到「材质」分页）。
    pub(in crate::features::wardrobe) fn toggle_armor_panel(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.armor.panel_open = !self.armor.panel_open;
        self.armor.cape_menu_open = false;
        if self.armor.panel_open {
            self.armor.active_tab = ArmorPanelTab::Material;
            self.armor.content_epoch = self.armor.content_epoch.wrapping_add(1);
            self.stop_nav_hold(cx);
            self.focus_handle.focus(window, cx);
            self.ensure_armor_catalog_loaded(false, cx);
        }
        cx.notify();
    }

    /// 关闭左侧外观工作台。
    pub(in crate::features::wardrobe) fn close_armor_panel(&mut self, cx: &mut Context<Self>) {
        if self.armor.panel_open || self.armor.cape_menu_open {
            self.armor.panel_open = false;
            self.armor.cape_menu_open = false;
            self.armor.hovered_trim_pattern = None;
            cx.notify();
        }
    }

    /// 切换正版多披风下拉浮层的展开状态。
    pub(in crate::features::wardrobe) fn toggle_cape_menu(&mut self, cx: &mut Context<Self>) {
        self.armor.cape_menu_open = !self.armor.cape_menu_open;
        cx.notify();
    }

    /// 收起正版多披风下拉浮层。
    pub(in crate::features::wardrobe) fn close_cape_menu(&mut self, cx: &mut Context<Self>) {
        if self.armor.cape_menu_open {
            self.armor.cape_menu_open = false;
            cx.notify();
        }
    }

    /// 清空内存中的临时盔甲编辑态并立即移除 3D 视口叠加层（不写入持久化存储，避免覆盖旧皮肤已保存穿搭）。
    pub(in crate::features::wardrobe) fn clear_transient_armor(&mut self, cx: &mut Context<Self>) {
        for slot in &mut self.armor.slots {
            *slot = ArmorSlotSelection::default();
        }
        self.rebuild_armor_overlay(cx);
    }

    /// 从当前选中的皮肤记录恢复持久化盔甲穿搭，并同步合成至 3D 视口。
    pub(in crate::features::wardrobe) fn load_armor_for_selected_skin(
        &mut self,
        cx: &mut Context<Self>,
    ) {
        let saved_loadout = self
            .library
            .selected_id
            .and_then(|id| self.library.skins.iter().find(|s| s.id == id))
            .and_then(|skin| skin.armor_loadout.as_ref());

        self.armor.slots = match saved_loadout {
            Some(loadout) => std::array::from_fn(|i| ArmorSlotSelection::from(&loadout.slots[i])),
            None => std::array::from_fn(|_| ArmorSlotSelection::default()),
        };

        self.rebuild_armor_overlay(cx);
    }

    /// 将当前 4 槽位盔甲穿搭立即同步回内存列表，并排队防抖异步落盘至本地 `skins.json`（全空时存为 `None`）。
    fn persist_active_armor_loadout(&mut self, cx: &mut Context<Self>) {
        let Some(active_id) = self.library.selected_id else {
            return;
        };
        let loadout = if self.armor.has_any_equipped() {
            Some(SavedArmorLoadout {
                slots: std::array::from_fn(|i| SavedArmorSlot::from(&self.armor.slots[i])),
            })
        } else {
            None
        };

        if let Some(skin) = self.library.skins.iter_mut().find(|s| s.id == active_id) {
            skin.armor_loadout = loadout.clone();
        }

        if self.library.store.is_none() {
            return;
        }
        self.armor.pending_persist.insert(active_id, loadout);

        if self.armor.persist_task.is_some() {
            return;
        }

        let task = cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(ARMOR_PERSIST_DEBOUNCE).await;

                let mut batch = Vec::new();
                let mut store = None;
                let keep_going = this
                    .update(cx, |page, _| {
                        if page.armor.pending_persist.is_empty() {
                            page.armor.persist_task = None;
                            return false;
                        }
                        store = page.library.store.clone();
                        batch = page.armor.pending_persist.drain().collect();
                        true
                    })
                    .unwrap_or(false);

                if !keep_going {
                    break;
                }

                let Some(store) = store else {
                    drop(this.update(cx, |page, _| {
                        page.armor.persist_task = None;
                    }));
                    break;
                };

                cx.background_executor()
                    .spawn(async move {
                        for (skin_id, pending_loadout) in batch {
                            if let Err(err) = store.set_armor_loadout(skin_id, pending_loadout) {
                                tracing::warn!(
                                    %skin_id,
                                    error = %err,
                                    "后台持久化皮肤盔甲穿搭失败"
                                );
                            }
                        }
                    })
                    .await;

                // 盔甲穿搭变更落盘后，刷新对应带盔甲的离线 3D 预览快照并清理旧缓存
                drop(this.update(cx, |page, cx| {
                    page.schedule_missing_previews(cx);
                    page.cleanup_orphaned_previews_in_background(cx);
                }));
            }
        });

        self.armor.persist_task = Some(task);
    }

    /// 按需在后台扫描本地客户端 `.jar` 并加载或提取盔甲资产目录。
    pub(in crate::features::wardrobe) fn ensure_armor_catalog_loaded(
        &mut self,
        force: bool,
        cx: &mut Context<Self>,
    ) {
        if !force && !matches!(self.armor.catalog_state, ArmorCatalogLoadState::Idle) {
            return;
        }

        let Some(paths) = cx
            .try_global::<AppState>()
            .and_then(|state| state.paths.clone())
        else {
            self.armor.catalog_state = ArmorCatalogLoadState::Unavailable;
            self.armor.load_task = None;
            cx.notify();
            return;
        };

        self.armor.catalog_state = ArmorCatalogLoadState::Loading;
        cx.notify();

        let task = cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { load_or_extract_armor_catalog(&paths, None) })
                .await;

            drop(this.update(cx, |page, cx| {
                page.armor.load_task = None;
                match result {
                    Ok(Some(catalog)) => {
                        page.armor.catalog_state = ArmorCatalogLoadState::Ready(Arc::new(catalog));
                        page.armor.texture_cache.clear();
                        if page.armor.has_any_equipped() {
                            page.rebuild_armor_overlay(cx);
                        }
                        page.schedule_missing_previews(cx);
                    }
                    Ok(None) => {
                        page.armor.catalog_state = ArmorCatalogLoadState::Unavailable;
                        page.schedule_missing_previews(cx);
                    }
                    Err(err) => {
                        tracing::warn!(%err, "加载或提取本地盔甲资产目录失败");
                        page.armor.catalog_state = ArmorCatalogLoadState::Unavailable;
                        page.schedule_missing_previews(cx);
                    }
                }
                cx.notify();
            }));
        });

        self.armor.load_task = Some(task);
    }

    /// 切换盔甲编辑分页（材质 / 纹饰）。
    pub(in crate::features::wardrobe) fn select_armor_tab(
        &mut self,
        tab: ArmorPanelTab,
        cx: &mut Context<Self>,
    ) {
        if self.armor.active_tab != tab {
            self.armor.active_tab = tab;
            self.armor.hovered_trim_pattern = None;
            self.armor.content_epoch = self.armor.content_epoch.wrapping_add(1);
            cx.notify();
        }
    }

    /// 切换当前编辑的盔甲槽位。
    pub(in crate::features::wardrobe) fn select_armor_slot(
        &mut self,
        slot: ArmorSlot,
        cx: &mut Context<Self>,
    ) {
        if self.armor.active_slot != slot {
            self.armor.active_slot = slot;
            self.armor.hovered_trim_pattern = None;
            self.armor.content_epoch = self.armor.content_epoch.wrapping_add(1);
            cx.notify();
        }
    }

    /// 更新当前悬停的纹饰图案下标（用于上方弹簧浮动标签）。
    pub(in crate::features::wardrobe) fn set_hovered_trim_pattern(
        &mut self,
        index: usize,
        hovered: bool,
        cx: &mut Context<Self>,
    ) {
        let next = if hovered {
            Some(index)
        } else if self.armor.hovered_trim_pattern == Some(index) {
            None
        } else {
            return;
        };
        if self.armor.hovered_trim_pattern != next {
            self.armor.hovered_trim_pattern = next;
            cx.notify();
        }
    }

    /// 切换当前选中槽位的盔甲材质（再次点击已穿戴材质即脱下当前部位并清空其纹饰与附魔流光）。
    pub(in crate::features::wardrobe) fn toggle_armor_material(
        &mut self,
        material_id: String,
        cx: &mut Context<Self>,
    ) {
        let active_idx = slot_index(self.armor.active_slot);
        if self.armor.slots[active_idx].material_id.as_deref() == Some(material_id.as_str()) {
            let slot = &mut self.armor.slots[active_idx];
            slot.material_id = None;
            slot.trim_pattern_id = None;
            slot.trim_material_id = None;
            slot.leather_color = None;
            slot.enchanted = false;
            self.persist_active_armor_loadout(cx);
            self.rebuild_armor_overlay(cx);
            cx.notify();
            return;
        }

        let Some((helmet_only, dyeable)) = self
            .armor
            .catalog()
            .and_then(|cat| cat.materials.iter().find(|m| m.id == material_id))
            .map(|m| (m.helmet_only, m.dyeable))
        else {
            return;
        };

        if helmet_only {
            let helmet = &mut self.armor.slots[slot_index(ArmorSlot::Helmet)];
            helmet.material_id = Some(material_id);
            if !dyeable {
                helmet.leather_color = None;
            }
            self.armor.active_slot = ArmorSlot::Helmet;
        } else {
            let slot = &mut self.armor.slots[active_idx];
            slot.material_id = Some(material_id);
            if !dyeable {
                slot.leather_color = None;
            }
        }

        self.persist_active_armor_loadout(cx);
        self.rebuild_armor_overlay(cx);
        cx.notify();
    }

    /// 切换当前槽位的皮革染色预设（再次点击同一颜色即取消染色并恢复原版棕色皮革）。
    pub(in crate::features::wardrobe) fn toggle_armor_leather_color(
        &mut self,
        color: [u8; 3],
        cx: &mut Context<Self>,
    ) {
        let slot = &mut self.armor.slots[slot_index(self.armor.active_slot)];
        if slot.leather_color == Some(color) {
            slot.leather_color = None;
        } else {
            slot.leather_color = Some(color);
        }
        self.persist_active_armor_loadout(cx);
        self.rebuild_armor_overlay(cx);
        cx.notify();
    }

    /// 切换当前槽位的纹饰图案（再次点击已选图案即取消纹饰；新选图案时自动补齐默认纹饰材料）。
    pub(in crate::features::wardrobe) fn toggle_armor_trim_pattern(
        &mut self,
        pattern_id: &str,
        cx: &mut Context<Self>,
    ) {
        let default_trim_mat = self
            .armor
            .catalog()
            .and_then(|cat| cat.trim_materials.first().map(|m| m.id.clone()));

        let slot = &mut self.armor.slots[slot_index(self.armor.active_slot)];
        if slot.material_id.is_none() {
            return;
        }
        if slot.trim_pattern_id.as_deref() == Some(pattern_id) {
            slot.trim_pattern_id = None;
            slot.trim_material_id = None;
        } else {
            slot.trim_pattern_id = Some(pattern_id.to_string());
            if slot.trim_material_id.is_none() {
                slot.trim_material_id = default_trim_mat;
            }
        }

        self.persist_active_armor_loadout(cx);
        self.rebuild_armor_overlay(cx);
        cx.notify();
    }

    /// 切换当前槽位的纹饰材料（若已穿盔甲但尚未选择纹饰图案，自动选用第一种图案以立即呈现效果）。
    pub(in crate::features::wardrobe) fn select_armor_trim_material(
        &mut self,
        trim_material_id: String,
        cx: &mut Context<Self>,
    ) {
        let default_pattern = self
            .armor
            .catalog()
            .and_then(|cat| cat.trim_patterns.first().map(|p| p.id.clone()));

        let slot = &mut self.armor.slots[slot_index(self.armor.active_slot)];
        if slot.material_id.is_none() {
            return;
        }
        if slot.trim_pattern_id.is_none() {
            slot.trim_pattern_id = default_pattern;
        }
        slot.trim_material_id = Some(trim_material_id);

        self.persist_active_armor_loadout(cx);
        self.rebuild_armor_overlay(cx);
        cx.notify();
    }

    /// 切换当前槽位的附魔流光开关（未穿戴盔甲时不可开启）。
    pub(in crate::features::wardrobe) fn toggle_armor_enchanted(&mut self, cx: &mut Context<Self>) {
        let slot = &mut self.armor.slots[slot_index(self.armor.active_slot)];
        if slot.material_id.is_none() {
            return;
        }
        slot.enchanted = !slot.enchanted;
        self.persist_active_armor_loadout(cx);
        self.rebuild_armor_overlay(cx);
        cx.notify();
    }

    /// 一键重置本地外观预览（清空 4 槽位盔甲与纹饰并隐藏本地披风预览，不触碰远端正版账号披风）。
    pub(in crate::features::wardrobe) fn reset_all_appearance(&mut self, cx: &mut Context<Self>) {
        self.armor.cape_menu_open = false;
        for slot in &mut self.armor.slots {
            *slot = ArmorSlotSelection::default();
        }
        self.persist_active_armor_loadout(cx);
        self.rebuild_armor_overlay(cx);

        self.viewport.update(cx, |vp, cx| {
            vp.set_cape_enabled(false, cx);
        });
        cx.notify();
    }
}

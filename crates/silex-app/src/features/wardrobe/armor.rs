//! 3D 皮肤衣柜盔甲试穿状态、本地 `.jar` 资产目录异步提取与 CPU 纹饰合成编排。

use std::collections::HashMap;
use std::sync::Arc;

use gpui_kit::{Context, Task, Window};
use silex_core::skin::{
    ArmorCatalog, ArmorMaterialEntry, ArmorTrimMaterialEntry, ArmorTrimPatternEntry,
    SavedArmorLoadout, SavedArmorSlot, load_or_extract_armor_catalog, read_cached_armor_png,
};
use silex_skin::{
    ArmorComposeInput, ArmorSlot, ArmorTexture, DEFAULT_LEATHER_COLOR, compose_armor_texture,
};

use super::WardrobePage;
use crate::app::AppState;
use crate::ui::skin_viewport::ViewportArmorSlot;

/// 合成盔甲纹理的内存缓存上限，避免长时间试穿后缓存无限增长。
const MAX_ARMOR_TEXTURE_CACHE_ENTRIES: usize = 64;

/// 材质网格中隐藏的特殊盔甲 ID（仅保留 6 种核心材质，统一构成 2×3 对称网格）。
pub(super) const HIDDEN_ARMOR_MATERIALS: &[&str] = &["chainmail", "turtle"];

/// 纹饰材料第一行固定排序（红石、青金石、树脂砖、铜锭、铁锭、下界合金锭）。
pub(super) const TRIM_MATERIAL_FIRST_ROW: &[&str] =
    &["redstone", "lapis", "resin", "copper", "iron", "netherite"];

/// 纹饰材料第二行固定排序（石英、紫水晶、绿宝石、钻石、金锭）。
pub(super) const TRIM_MATERIAL_SECOND_ROW: &[&str] =
    &["quartz", "amethyst", "emerald", "diamond", "gold"];

/// 皮革盔甲全部 16 种 Minecraft 原版染料 RGB 预设（按色相与明暗分组，便于 2×8 对称排布）。
pub(super) const LEATHER_DYE_PRESETS: &[(&str, [u8; 3])] = &[
    // 第一行：中性色与暖色系（8 色）
    ("white", [249, 255, 254]),
    ("light_gray", [157, 157, 151]),
    ("gray", [71, 79, 82]),
    ("black", [29, 29, 33]),
    ("brown", [131, 84, 50]),
    ("red", [176, 46, 38]),
    ("orange", [249, 128, 29]),
    ("yellow", [254, 216, 61]),
    // 第二行：冷色与紫粉系（8 色）
    ("lime", [128, 199, 31]),
    ("green", [94, 124, 22]),
    ("cyan", [22, 156, 156]),
    ("light_blue", [58, 179, 218]),
    ("blue", [60, 68, 170]),
    ("purple", [137, 50, 184]),
    ("magenta", [199, 78, 189]),
    ("pink", [243, 139, 170]),
];

/// 返回盔甲槽位在 4 槽位固定数组中的下标（`[Helmet, Chestplate, Leggings, Boots]`）。
pub(super) const fn slot_index(slot: ArmorSlot) -> usize {
    match slot {
        ArmorSlot::Helmet => 0,
        ArmorSlot::Chestplate => 1,
        ArmorSlot::Leggings => 2,
        ArmorSlot::Boots => 3,
    }
}

/// 单个盔甲槽位的材质、纹饰与附魔选择态。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct ArmorSlotSelection {
    pub(super) material_id: Option<String>,
    pub(super) trim_pattern_id: Option<String>,
    pub(super) trim_material_id: Option<String>,
    pub(super) leather_color: Option<[u8; 3]>,
    pub(super) enchanted: bool,
}

impl From<&ArmorSlotSelection> for SavedArmorSlot {
    fn from(slot: &ArmorSlotSelection) -> Self {
        Self {
            material_id: slot.material_id.clone(),
            trim_pattern_id: slot.trim_pattern_id.clone(),
            trim_material_id: slot.trim_material_id.clone(),
            leather_color: slot.leather_color,
            enchanted: slot.enchanted,
        }
    }
}

impl From<&SavedArmorSlot> for ArmorSlotSelection {
    fn from(slot: &SavedArmorSlot) -> Self {
        Self {
            material_id: slot.material_id.clone(),
            trim_pattern_id: slot.trim_pattern_id.clone(),
            trim_material_id: slot.trim_material_id.clone(),
            leather_color: slot.leather_color,
            enchanted: slot.enchanted,
        }
    }
}

/// 本地客户端 `.jar` 盔甲资产目录的加载状态。
#[derive(Default)]
pub(super) enum ArmorCatalogLoadState {
    #[default]
    Idle,
    Loading,
    Ready(Arc<ArmorCatalog>),
    Unavailable,
}

/// 外观工作台内部盔甲编辑分页。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum ArmorPanelTab {
    /// 盔甲材质与皮革染色。
    #[default]
    Material,
    /// 纹饰图案与纹饰材料。
    Trim,
}

/// 衣柜盔甲与纹饰试穿工作台状态。
pub(super) struct WardrobeArmorState {
    /// 左侧饰品工作台是否展开。
    pub(super) panel_open: bool,
    /// 当前活跃的盔甲编辑分页（材质 / 纹饰）。
    pub(super) active_tab: ArmorPanelTab,
    /// 当前编辑的目标装备槽位。
    pub(super) active_slot: ArmorSlot,
    /// 槽位或分页切换代际号（用于驱动面板内部网格错峰入场动效）。
    pub(super) content_epoch: u64,
    /// 当前鼠标悬停的纹饰图案下标（用于驱动上方弹簧浮动名称气泡）。
    pub(super) hovered_trim_pattern: Option<usize>,
    /// 4 个装备槽位的试穿配置。
    pub(super) slots: [ArmorSlotSelection; 4],
    /// 本地盔甲资产目录加载状态。
    pub(super) catalog_state: ArmorCatalogLoadState,
    /// 后台资产扫描与提取任务句柄（托管取消，绝不 `.detach()`）。
    pub(super) load_task: Option<Task<()>>,
    /// 已合成的盔甲纹理缓存（Key 为合成签名）。
    pub(super) texture_cache: HashMap<String, Arc<ArmorTexture>>,
}

impl Default for WardrobeArmorState {
    fn default() -> Self {
        Self {
            panel_open: false,
            active_tab: ArmorPanelTab::Material,
            active_slot: ArmorSlot::Helmet,
            content_epoch: 0,
            hovered_trim_pattern: None,
            slots: std::array::from_fn(|_| ArmorSlotSelection::default()),
            catalog_state: ArmorCatalogLoadState::Idle,
            load_task: None,
            texture_cache: HashMap::new(),
        }
    }
}

impl WardrobeArmorState {
    /// 当前是否已穿戴任意一件盔甲。
    pub(super) fn has_any_equipped(&self) -> bool {
        self.slots.iter().any(|slot| slot.material_id.is_some())
    }

    /// 获取当前正在编辑槽位的只读选择态。
    pub(super) fn active_selection(&self) -> &ArmorSlotSelection {
        &self.slots[slot_index(self.active_slot)]
    }

    /// 获取已就绪的本地盔甲资产目录。
    pub(super) fn catalog(&self) -> Option<&Arc<ArmorCatalog>> {
        match &self.catalog_state {
            ArmorCatalogLoadState::Ready(catalog) => Some(catalog),
            ArmorCatalogLoadState::Idle
            | ArmorCatalogLoadState::Loading
            | ArmorCatalogLoadState::Unavailable => None,
        }
    }
}

impl WardrobePage {
    /// 切换左侧外观工作台的展开状态（每次打开默认回到「材质」分页）。
    pub(super) fn toggle_armor_panel(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.armor.panel_open = !self.armor.panel_open;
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
    pub(super) fn close_armor_panel(&mut self, cx: &mut Context<Self>) {
        if self.armor.panel_open {
            self.armor.panel_open = false;
            self.armor.hovered_trim_pattern = None;
            cx.notify();
        }
    }

    /// 从当前选中的皮肤记录恢复持久化盔甲穿搭，并同步合成至 3D 视口。
    pub(super) fn load_armor_for_selected_skin(&mut self, cx: &mut Context<Self>) {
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

    /// 将当前 4 槽位盔甲穿搭持久化回内存列表与本地 `skins.json`（全空时存为 `None`）。
    fn persist_active_armor_loadout(&mut self) {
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

        if let Some(store) = self.library.store.as_ref()
            && let Err(err) = store.set_armor_loadout(active_id, loadout)
        {
            tracing::warn!(%active_id, error = %err, "持久化皮肤盔甲穿搭失败");
        }
    }

    /// 按需在后台扫描本地客户端 `.jar` 并加载或提取盔甲资产目录。
    pub(super) fn ensure_armor_catalog_loaded(&mut self, force: bool, cx: &mut Context<Self>) {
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
                    }
                    Ok(None) => {
                        page.armor.catalog_state = ArmorCatalogLoadState::Unavailable;
                    }
                    Err(err) => {
                        tracing::warn!(%err, "加载或提取本地盔甲资产目录失败");
                        page.armor.catalog_state = ArmorCatalogLoadState::Unavailable;
                    }
                }
                cx.notify();
            }));
        });

        self.armor.load_task = Some(task);
    }

    /// 切换盔甲编辑分页（材质 / 纹饰）。
    pub(super) fn select_armor_tab(&mut self, tab: ArmorPanelTab, cx: &mut Context<Self>) {
        if self.armor.active_tab != tab {
            self.armor.active_tab = tab;
            self.armor.hovered_trim_pattern = None;
            self.armor.content_epoch = self.armor.content_epoch.wrapping_add(1);
            cx.notify();
        }
    }

    /// 切换当前编辑的盔甲槽位。
    pub(super) fn select_armor_slot(&mut self, slot: ArmorSlot, cx: &mut Context<Self>) {
        if self.armor.active_slot != slot {
            self.armor.active_slot = slot;
            self.armor.hovered_trim_pattern = None;
            self.armor.content_epoch = self.armor.content_epoch.wrapping_add(1);
            cx.notify();
        }
    }

    /// 更新当前悬停的纹饰图案下标（用于上方弹簧浮动标签）。
    pub(super) fn set_hovered_trim_pattern(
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
    pub(super) fn toggle_armor_material(&mut self, material_id: String, cx: &mut Context<Self>) {
        let active_idx = slot_index(self.armor.active_slot);
        if self.armor.slots[active_idx].material_id.as_deref() == Some(material_id.as_str()) {
            let slot = &mut self.armor.slots[active_idx];
            slot.material_id = None;
            slot.trim_pattern_id = None;
            slot.trim_material_id = None;
            slot.leather_color = None;
            slot.enchanted = false;
            self.persist_active_armor_loadout();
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

        self.persist_active_armor_loadout();
        self.rebuild_armor_overlay(cx);
        cx.notify();
    }

    /// 切换当前槽位的皮革染色预设（再次点击同一颜色即取消染色并恢复原版棕色皮革）。
    pub(super) fn toggle_armor_leather_color(&mut self, color: [u8; 3], cx: &mut Context<Self>) {
        let slot = &mut self.armor.slots[slot_index(self.armor.active_slot)];
        if slot.leather_color == Some(color) {
            slot.leather_color = None;
        } else {
            slot.leather_color = Some(color);
        }
        self.persist_active_armor_loadout();
        self.rebuild_armor_overlay(cx);
        cx.notify();
    }

    /// 切换当前槽位的纹饰图案（再次点击已选图案即取消纹饰；新选图案时自动补齐默认纹饰材料）。
    pub(super) fn toggle_armor_trim_pattern(&mut self, pattern_id: &str, cx: &mut Context<Self>) {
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

        self.persist_active_armor_loadout();
        self.rebuild_armor_overlay(cx);
        cx.notify();
    }

    /// 切换当前槽位的纹饰材料（若已穿盔甲但尚未选择纹饰图案，自动选用第一种图案以立即呈现效果）。
    pub(super) fn select_armor_trim_material(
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

        self.persist_active_armor_loadout();
        self.rebuild_armor_overlay(cx);
        cx.notify();
    }

    /// 切换当前槽位的附魔流光开关（未穿戴盔甲时不可开启）。
    pub(super) fn toggle_armor_enchanted(&mut self, cx: &mut Context<Self>) {
        let slot = &mut self.armor.slots[slot_index(self.armor.active_slot)];
        if slot.material_id.is_none() {
            return;
        }
        slot.enchanted = !slot.enchanted;
        self.persist_active_armor_loadout();
        self.rebuild_armor_overlay(cx);
        cx.notify();
    }

    /// 一键重置并卸下全部外观（清空 4 槽位盔甲与纹饰，同时关闭披风）。
    pub(super) fn reset_all_appearance(&mut self, cx: &mut Context<Self>) {
        for slot in &mut self.armor.slots {
            *slot = ArmorSlotSelection::default();
        }
        self.persist_active_armor_loadout();
        self.rebuild_armor_overlay(cx);

        if self.account_sync.active_cape_id.is_some() {
            self.select_microsoft_cape(None, None, cx);
        } else {
            self.viewport.update(cx, |vp, cx| {
                vp.set_cape_enabled(false, cx);
            });
        }
        cx.notify();
    }

    /// 按当前 4 槽位配置合成（或复用缓存）盔甲纹理并同步下发至 3D 视口。
    pub(super) fn rebuild_armor_overlay(&mut self, cx: &mut Context<Self>) {
        let Some(catalog) = self.armor.catalog().cloned() else {
            self.viewport.update(cx, |vp, cx| {
                vp.set_armor_slots([None, None, None, None], cx)
            });
            return;
        };

        let mut composed_slots: [Option<ViewportArmorSlot>; 4] = [None, None, None, None];
        for slot_kind in ArmorSlot::ALL {
            let idx = slot_index(slot_kind);
            let selection = self.armor.slots[idx].clone();
            let Some(material_id) = selection.material_id.as_deref() else {
                continue;
            };
            let Some(mat) = catalog.materials.iter().find(|m| m.id == material_id) else {
                continue;
            };
            if mat.helmet_only && slot_kind != ArmorSlot::Helmet {
                continue;
            }

            let is_leggings = slot_kind == ArmorSlot::Leggings;
            let trim_pattern = selection
                .trim_pattern_id
                .as_deref()
                .and_then(|id| catalog.trim_patterns.iter().find(|p| p.id == id));
            let trim_material = selection
                .trim_material_id
                .as_deref()
                .and_then(|id| catalog.trim_materials.iter().find(|m| m.id == id));

            let cache_key = build_armor_cache_key(
                is_leggings,
                mat,
                selection.leather_color,
                trim_pattern,
                trim_material,
            );

            let texture = if let Some(cached) = self.armor.texture_cache.get(&cache_key) {
                Some(Arc::clone(cached))
            } else {
                compose_slot_texture(
                    &catalog,
                    is_leggings,
                    mat,
                    selection.leather_color,
                    trim_pattern,
                    trim_material,
                )
                .map(|tex| {
                    let arc = Arc::new(tex);
                    if self.armor.texture_cache.len() >= MAX_ARMOR_TEXTURE_CACHE_ENTRIES {
                        self.armor.texture_cache.clear();
                    }
                    self.armor.texture_cache.insert(cache_key, Arc::clone(&arc));
                    arc
                })
            };

            if let Some(texture) = texture {
                composed_slots[idx] = Some(ViewportArmorSlot {
                    texture,
                    enchanted: selection.enchanted,
                });
            }
        }

        self.viewport
            .update(cx, |vp, cx| vp.set_armor_slots(composed_slots, cx));
    }
}

/// 构造单个槽位合成纹理的稳定缓存键。
fn build_armor_cache_key(
    is_leggings: bool,
    material: &ArmorMaterialEntry,
    leather_color: Option<[u8; 3]>,
    trim_pattern: Option<&ArmorTrimPatternEntry>,
    trim_material: Option<&ArmorTrimMaterialEntry>,
) -> String {
    let layer = if is_leggings { "l2" } else { "l1" };
    let dye = match (material.dyeable, leather_color) {
        (true, Some([r, g, b])) => format!("{r:02x}{g:02x}{b:02x}"),
        _ => String::from("none"),
    };
    let pat = trim_pattern.map_or("none", |p| p.id.as_str());
    let trim_mat = trim_material.map_or("none", |m| m.id.as_str());
    format!("{layer}:{}:{dye}:{pat}:{trim_mat}", material.id)
}

/// 读取缓存 PNG 并调用 `silex_skin::compose_armor_texture` 合成单件盔甲纹理。
fn compose_slot_texture(
    catalog: &ArmorCatalog,
    is_leggings: bool,
    material: &ArmorMaterialEntry,
    leather_color: Option<[u8; 3]>,
    trim_pattern: Option<&ArmorTrimPatternEntry>,
    trim_material: Option<&ArmorTrimMaterialEntry>,
) -> Option<ArmorTexture> {
    let base_path = if is_leggings {
        material.layer2_path.as_deref()?
    } else {
        material.layer1_path.as_deref()?
    };
    let base_png = match read_cached_armor_png(catalog, base_path) {
        Ok(bytes) => bytes,
        Err(err) => {
            tracing::warn!(%err, material = %material.id, "读取盔甲底图缓存失败");
            return None;
        }
    };

    let overlay_path = if is_leggings {
        material.layer2_overlay_path.as_deref()
    } else {
        material.layer1_overlay_path.as_deref()
    };
    let overlay_png = overlay_path.and_then(|path| read_cached_armor_png(catalog, path).ok());

    let trim_mask_path = trim_pattern.and_then(|pat| {
        if is_leggings {
            pat.layer2_mask_path.as_deref()
        } else {
            Some(pat.layer1_mask_path.as_path())
        }
    });
    let trim_mask_png = trim_mask_path.and_then(|path| read_cached_armor_png(catalog, path).ok());

    let (trim_base_palette_png, trim_material_palette_png) = if trim_mask_png.is_some() {
        let base_pal = catalog
            .trim_base_palette
            .as_deref()
            .and_then(|path| read_cached_armor_png(catalog, path).ok());
        let mat_pal = trim_material.and_then(|tm| {
            // 同材质搭配时自动切换深色调色板，保持原版高对比度层次
            let pal_path = if tm.id == material.id {
                tm.darker_palette_path
                    .as_deref()
                    .unwrap_or(tm.palette_path.as_path())
            } else {
                tm.palette_path.as_path()
            };
            read_cached_armor_png(catalog, pal_path).ok()
        });
        (base_pal, mat_pal)
    } else {
        (None, None)
    };

    let base_tint = if material.dyeable {
        Some(leather_color.unwrap_or(DEFAULT_LEATHER_COLOR))
    } else {
        None
    };

    match compose_armor_texture(&ArmorComposeInput {
        base_png: &base_png,
        base_tint,
        overlay_png: overlay_png.as_deref(),
        trim_mask_png: trim_mask_png.as_deref(),
        trim_base_palette_png: trim_base_palette_png.as_deref(),
        trim_material_palette_png: trim_material_palette_png.as_deref(),
    }) {
        Ok(tex) => Some(tex),
        Err(err) => {
            tracing::warn!(%err, material = %material.id, "合成盔甲纹理失败");
            None
        }
    }
}

//! 3D 皮肤衣柜盔甲试穿状态、预设常量与数据模型。

mod actions;
mod compose;

use std::collections::HashMap;
use std::sync::Arc;

use gpui_kit::Task;
use silex_core::skin::{ArmorCatalog, SavedArmorLoadout, SavedArmorSlot};
use silex_skin::{ArmorSlot, ArmorTexture};
use uuid::Uuid;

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
    /// 正版多披风下拉浮层是否展开。
    pub(super) cape_menu_open: bool,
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
    /// 盔甲纹理后台合成代际号（防止快速连续切换时旧合成结果乱序回写）。
    pub(super) compose_epoch: u64,
    /// 盔甲纹理后台合成任务句柄（新请求覆盖或切页时自动取消）。
    pub(super) compose_task: Option<Task<()>>,
    /// 待落盘的皮肤盔甲穿搭变更队列（按皮肤 ID 去重合并，供防抖后台任务串行写盘）。
    pub(super) pending_persist: HashMap<Uuid, Option<SavedArmorLoadout>>,
    /// 盔甲穿搭防抖持久化后台任务句柄（串行落盘且绝不 `.detach()`）。
    pub(super) persist_task: Option<Task<()>>,
    /// 已合成的盔甲纹理缓存（Key 为合成签名）。
    pub(super) texture_cache: HashMap<String, Arc<ArmorTexture>>,
}

impl Default for WardrobeArmorState {
    fn default() -> Self {
        Self {
            panel_open: false,
            cape_menu_open: false,
            active_tab: ArmorPanelTab::Material,
            active_slot: ArmorSlot::Helmet,
            content_epoch: 0,
            hovered_trim_pattern: None,
            slots: std::array::from_fn(|_| ArmorSlotSelection::default()),
            catalog_state: ArmorCatalogLoadState::Idle,
            load_task: None,
            compose_epoch: 0,
            compose_task: None,
            pending_persist: HashMap::new(),
            persist_task: None,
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

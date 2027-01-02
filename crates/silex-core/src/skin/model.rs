//! 皮肤库数据模型。

use serde::{Deserialize, Serialize};
use uuid::Uuid;

pub use crate::auth::model::SkinModelVariant;

/// 皮肤库索引格式版本号。
pub const SKIN_LIBRARY_SCHEMA_VERSION: u32 = 1;

/// 单个盔甲槽位的持久化穿搭配置（材质、纹饰、皮革染色与附魔光效）。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedArmorSlot {
    /// 盔甲材质 ID（如 `"diamond"`、`"leather"`），`None` 表示该槽位未装备。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub material_id: Option<String>,
    /// 盔甲纹饰图案 ID（如 `"sentry"`、`"silence"`），`None` 表示无纹饰。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trim_pattern_id: Option<String>,
    /// 盔甲纹饰材质 ID（如 `"amethyst"`、`"gold"`），`None` 表示无纹饰材质。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trim_material_id: Option<String>,
    /// 皮革盔甲 RGB 染色值，`None` 表示未指定自定义染色。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub leather_color: Option<[u8; 3]>,
    /// 是否启用附魔流光效果。
    #[serde(default)]
    pub enchanted: bool,
}

impl SavedArmorSlot {
    /// 当该槽位未装备盔甲时返回 `true`。
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.material_id.is_none()
    }
}

/// 单条皮肤记录关联的四槽位盔甲穿搭方案（按 `[Helmet, Chestplate, Leggings, Boots]` 顺序）。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedArmorLoadout {
    /// 四个盔甲槽位配置，顺序固定为头盔、胸甲、护腿、靴子。
    pub slots: [SavedArmorSlot; 4],
}

impl SavedArmorLoadout {
    /// 当所有槽位均未装备盔甲时返回 `true`。
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.slots.iter().all(SavedArmorSlot::is_empty)
    }
}

/// 皮肤库中单条皮肤记录。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedSkin {
    /// 稳定唯一 ID。
    pub id: Uuid,
    /// 皮肤显示名称。
    pub name: String,
    /// 原始 PNG 字节的小写 SHA-256 摘要。
    pub sha256: String,
    /// 角色手臂模型变体（Classic / Slim）。
    pub variant: SkinModelVariant,
    /// 导入时间戳（Unix 毫秒）。
    #[serde(default)]
    pub created_at_ms: i64,
    /// 可选的盔甲与纹饰穿搭配置（全空时规范化为 `None`）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub armor_loadout: Option<SavedArmorLoadout>,
}

impl SavedSkin {
    /// 返回用于离线预览缓存键的稳定组合键（含已保存的盔甲与纹饰穿搭哈希）。
    #[must_use]
    pub fn preview_cache_key(&self) -> String {
        crate::skin::preview_cache::compute_preview_cache_key_with_armor(
            &self.sha256,
            self.variant,
            self.armor_loadout.as_ref(),
        )
    }

    /// 该皮肤是否配置了至少一件已穿戴的盔甲。
    #[must_use]
    pub fn has_armor_loadout(&self) -> bool {
        self.armor_loadout
            .as_ref()
            .is_some_and(|loadout| !loadout.is_empty())
    }
}

/// 持久化至 `skins.json` 的皮肤库索引结构。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SkinLibraryIndex {
    /// 索引结构版本号。
    pub version: u32,
    /// 皮肤列表。
    pub skins: Vec<SavedSkin>,
}

impl Default for SkinLibraryIndex {
    fn default() -> Self {
        Self {
            version: SKIN_LIBRARY_SCHEMA_VERSION,
            skins: Vec::new(),
        }
    }
}

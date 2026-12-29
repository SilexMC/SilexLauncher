//! 皮肤库数据模型。

use serde::{Deserialize, Serialize};
use uuid::Uuid;

pub use crate::auth::model::SkinModelVariant;

/// 皮肤库索引格式版本号。
pub const SKIN_LIBRARY_SCHEMA_VERSION: u32 = 1;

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
}

impl SavedSkin {
    /// 返回用于离线预览缓存键的稳定组合键。
    #[must_use]
    pub fn preview_cache_key(&self) -> String {
        crate::skin::preview_cache::compute_preview_cache_key(&self.sha256, self.variant)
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

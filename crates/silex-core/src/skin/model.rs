//! 皮肤库数据模型。

use serde::{Deserialize, Serialize};
use silex_skin::SkinVariant;
use uuid::Uuid;

/// 皮肤库索引格式版本号。
pub const SKIN_LIBRARY_SCHEMA_VERSION: u32 = 1;

/// 皮肤库中可序列化的角色手臂模型变体。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SkinModelVariant {
    /// 经典 4px 手臂（Steve）。
    Classic,
    /// 纤细 3px 手臂（Alex）。
    Slim,
}

impl SkinModelVariant {
    /// 返回用于缓存键计算的稳定小写标识符。
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Classic => "classic",
            Self::Slim => "slim",
        }
    }
}

impl From<SkinModelVariant> for SkinVariant {
    fn from(value: SkinModelVariant) -> Self {
        match value {
            SkinModelVariant::Classic => Self::Classic,
            SkinModelVariant::Slim => Self::Slim,
        }
    }
}

impl From<SkinVariant> for SkinModelVariant {
    fn from(value: SkinVariant) -> Self {
        match value {
            SkinVariant::Classic => Self::Classic,
            SkinVariant::Slim => Self::Slim,
        }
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

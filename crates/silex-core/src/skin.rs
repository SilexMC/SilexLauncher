//! Layer 2 3D 皮肤衣柜核心持久化存储、远端同步与离线 WebP 缩略图缓存域。

mod armor;
mod model;
mod preview_cache;
mod remote;
mod store;

#[cfg(test)]
#[path = "../tests/unit/skin.rs"]
mod tests;

pub use armor::{
    ARMOR_CATALOG_SCHEMA_VERSION, ArmorCatalog, ArmorMaterialEntry, ArmorTrimMaterialEntry,
    ArmorTrimPatternEntry, load_or_extract_armor_catalog, read_cached_armor_png,
};
pub use model::{
    SKIN_LIBRARY_SCHEMA_VERSION, SavedArmorLoadout, SavedArmorSlot, SavedSkin, SkinLibraryIndex,
    SkinModelVariant,
};
pub use preview_cache::{
    SkinPreviewCache, compute_preview_cache_key, compute_preview_cache_key_with_armor,
};
pub use remote::{
    MOJANG_SERVICES_BASE_URL, RemoteCape, RemoteProfileSkins, download_cape_texture,
    download_texture_bytes, fetch_microsoft_profile_skins_from, fetch_remote_profile_skins,
    fetch_yggdrasil_profile_skins, set_microsoft_active_cape, set_microsoft_active_cape_at,
    upload_microsoft_skin_to, upload_skin_to_account, upload_yggdrasil_skin,
};
pub use store::{ImportSkinOutcome, SkinStore};

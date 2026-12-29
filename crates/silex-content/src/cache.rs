//! 远程元数据与图标缓存模块（SQLite 元数据索引 + 磁盘 128x128 WebP 图标管线）。
//!
//! - `types`：公共缓存条目、配额常量、诚实统计与淘汰报告类型；
//! - `policy`：分类隔离配额、硬过期时长与淘汰优先级策略表；
//! - `storage`：SQLite Schema 迁移、Raw Deflate 编解码、内存分类字节计数器与合并 LRU Touch 队列；
//! - `remote`：[`RemoteCache`] 的 WAL 读写分离、SWR 查询、图片索引管理、分类隔离淘汰与维护清理；
//! - `image`：[`ImageCache`] 的单飞去重、条件请求 304 闭环、静态 WebP 转码与动图流式规范化。

mod image;
mod policy;
mod remote;
mod storage;
mod types;

#[cfg(test)]
pub(crate) use crate::unix_timestamp_secs;
#[cfg(test)]
pub(crate) use image::{
    ANIMATED_ICON_MAX_DIMENSION, ANIMATED_ICON_MAX_FRAMES, ICON_MAX_DIMENSION,
    MAX_ANIMATED_DECODED_BYTES, MAX_REENCODED_ANIMATED_BYTES, icon_needs_light_backdrop,
    transcode_icon_preserving_animation_with_backdrop,
    transcode_icon_preserving_animation_with_budget, transcode_icon_to_webp_128,
};
pub use image::{
    CachedImage, DEFAULT_IMAGE_CONCURRENCY, ImageCache, UrlCandidateResolver,
    transcode_icon_to_webp_128_with_backdrop, url_hash,
};
#[cfg(test)]
pub(crate) use policy::{
    CATEGORY_HASH_MISS, CATEGORY_LOADER_LIST, CATEGORY_PROJECT, CATEGORY_SEARCH, CATEGORY_VERSIONS,
    EvictionPriority, HARD_TTL_DEFAULT, HARD_TTL_HASH_MISS, HARD_TTL_LOADER_LIST, HARD_TTL_PROJECT,
    HARD_TTL_SEARCH, HARD_TTL_VERSIONS, MAX_SINGLE_METADATA_ENTRY_BYTES, MAX_VERSIONS_ENTRIES,
    SOFT_TTL_HASH_MISS, policy_for_category,
};
pub use remote::RemoteCache;
#[cfg(test)]
pub(crate) use storage::codec::{ENCODING_PLAIN_UTF8, ENCODING_RAW_DEFLATE};
#[cfg(test)]
pub(crate) use storage::schema::REMOTE_CACHE_SCHEMA_VERSION;
pub use types::{
    CacheLookup, CacheStats, DEFAULT_MAX_CACHE_BYTES, EvictionReport, MetadataEntry, MetadataMeta,
    MetadataWriteItem,
};
#[cfg(test)]
pub(crate) use types::{
    DEFAULT_MAX_IMAGE_CACHE_BYTES, DEFAULT_MAX_METADATA_CACHE_BYTES, ImageCacheRecord,
};

#[cfg(test)]
#[path = "../tests/unit/cache.rs"]
mod tests;

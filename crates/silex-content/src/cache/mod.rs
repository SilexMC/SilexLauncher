//! 远程元数据与图标缓存模块（SQLite 元数据索引 + 磁盘 128x128 WebP 图标管线）。
//!
//! - `schema`：`remote_cache.db` 的版本化 SQLite Schema 与 PRAGMA 治理（严格禁止存图片二进制 BLOB）；
//! - `types`：公共缓存条目、配额常量、统计与淘汰报告类型；
//! - `metadata`：[`RemoteCache`] 的 SWR 查询与记录 CRUD；
//! - `eviction`：[`RemoteCache`] 的分项/全局 LRU 分批淘汰、硬 TTL 清理、全量清空与孤儿文件回收；
//! - `image_codec`：图标哈希摘要、流式动图解码规范化、WebP 转码、透明底色检测与原子落盘；
//! - `image`：[`ImageCache`] 的单飞去重、信号量限流与候选镜像回退。

pub mod eviction;
pub mod image;
pub mod image_codec;
pub mod metadata;
pub mod schema;
pub mod types;

pub use image::{
    CachedImage, DEFAULT_IMAGE_CONCURRENCY, DEFAULT_IMAGE_REQUEST_TIMEOUT, DEFAULT_IMAGE_SOFT_TTL,
    ImageCache, UrlCandidateResolver,
};
pub use image_codec::{
    ANIMATED_ICON_MAX_DIMENSION, ANIMATED_ICON_MAX_FRAMES, ICON_MAX_DIMENSION,
    MAX_ANIMATED_DECODED_BYTES, MAX_REENCODED_ANIMATED_BYTES, icon_needs_light_backdrop,
    transcode_icon_preserving_animation, transcode_icon_preserving_animation_with_backdrop,
    transcode_icon_to_webp_128, transcode_icon_to_webp_128_with_backdrop, url_hash,
};
pub use metadata::RemoteCache;
pub use schema::REMOTE_CACHE_SCHEMA_VERSION;
pub use types::{
    CacheLookup, CacheStats, DEFAULT_MAX_CACHE_BYTES, DEFAULT_MAX_IMAGE_CACHE_BYTES,
    DEFAULT_MAX_METADATA_CACHE_BYTES, EvictionReport, HARD_TTL_PROJECT, HARD_TTL_SEARCH,
    HARD_TTL_VERSIONS, ImageCacheRecord, MAX_VERSIONS_ENTRIES, MetadataEntry,
};

#[cfg(test)]
#[path = "../../tests/cache/unit.rs"]
mod tests;

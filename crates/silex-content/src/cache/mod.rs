//! 远程元数据与图标缓存模块（SQLite 元数据索引 + 磁盘 128x128 WebP 图标管线）。
//!
//! - `schema`：`remote_cache.db` 的版本化 SQLite Schema 与 PRAGMA 治理（严格禁止存图片二进制 BLOB）；
//! - `codec`：元数据载荷的自适应 Raw Deflate 透明压缩与安全解码；
//! - `policy`：分类隔离配额、硬过期时长与淘汰优先级策略表；
//! - `counters`：内存实时分类字节计数器，消除每次写入执行全表聚合；
//! - `touches`：内存合并 LRU Touch 队列，保证读路径纯只读、零写盘、零写锁争用；
//! - `types`：公共缓存条目、配额常量、诚实统计与淘汰报告类型；
//! - `metadata`：[`RemoteCache`] 的 WAL 读写分离、SWR 查询、轻量预检、单条准入控制批量写入与负缓存辅助；
//! - `eviction`：[`RemoteCache`] 的分类隔离高低水位淘汰、价值感知保活、硬 TTL 清理与物理空间回收；
//! - `image_codec`：图标哈希摘要、流式动图解码规范化、WebP 转码、透明底色检测与原子落盘；
//! - `image`：[`ImageCache`] 的单飞去重、条件请求 304 闭环、信号量限流与候选镜像回退。

pub(crate) mod codec;
pub(crate) mod counters;
pub mod eviction;
pub mod image;
pub mod image_codec;
pub mod metadata;
pub mod policy;
pub mod schema;
pub(crate) mod touches;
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
pub use policy::{
    CATEGORY_HASH_MISS, CATEGORY_LOADER_LIST, CATEGORY_PROJECT, CATEGORY_SEARCH, CATEGORY_VERSIONS,
    CategoryPolicy, EVICTION_LOW_WATERMARK_PERCENT, EvictionPriority, HARD_TTL_DEFAULT,
    HARD_TTL_HASH_MISS, HARD_TTL_LOADER_LIST, HARD_TTL_PROJECT, HARD_TTL_SEARCH, HARD_TTL_VERSIONS,
    KNOWN_METADATA_CATEGORIES, MAX_SINGLE_METADATA_ENTRY_BYTES, MAX_VERSIONS_ENTRIES,
    SOFT_TTL_HASH_MISS, policy_for_category,
};
pub use schema::REMOTE_CACHE_SCHEMA_VERSION;
pub use types::{
    CacheLookup, CacheStats, DEFAULT_MAX_CACHE_BYTES, DEFAULT_MAX_IMAGE_CACHE_BYTES,
    DEFAULT_MAX_METADATA_CACHE_BYTES, EvictionReport, ImageCacheRecord, MetadataEntry,
    MetadataMeta, MetadataWriteItem,
};

#[cfg(test)]
#[path = "../../tests/cache/unit.rs"]
mod tests;

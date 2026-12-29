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

pub(crate) use image::transcode_icon_preserving_animation_with_budget;
pub use image::{
    ANIMATED_ICON_MAX_DIMENSION, ANIMATED_ICON_MAX_FRAMES, CachedImage, DEFAULT_IMAGE_CONCURRENCY,
    DEFAULT_IMAGE_REQUEST_TIMEOUT, DEFAULT_IMAGE_SOFT_TTL, ICON_MAX_DIMENSION, ImageCache,
    MAX_ANIMATED_DECODED_BYTES, MAX_REENCODED_ANIMATED_BYTES, UrlCandidateResolver,
    icon_needs_light_backdrop, transcode_icon_preserving_animation,
    transcode_icon_preserving_animation_with_backdrop, transcode_icon_to_webp_128,
    transcode_icon_to_webp_128_with_backdrop, url_hash,
};
pub use policy::{
    CATEGORY_HASH_MISS, CATEGORY_LOADER_LIST, CATEGORY_PROJECT, CATEGORY_SEARCH, CATEGORY_VERSIONS,
    CategoryPolicy, EVICTION_LOW_WATERMARK_PERCENT, EvictionPriority, HARD_TTL_DEFAULT,
    HARD_TTL_HASH_MISS, HARD_TTL_LOADER_LIST, HARD_TTL_PROJECT, HARD_TTL_SEARCH, HARD_TTL_VERSIONS,
    KNOWN_METADATA_CATEGORIES, MAX_SINGLE_METADATA_ENTRY_BYTES, MAX_VERSIONS_ENTRIES,
    SOFT_TTL_HASH_MISS, policy_for_category,
};
pub use remote::RemoteCache;
pub use storage::REMOTE_CACHE_SCHEMA_VERSION;
pub(crate) use storage::codec::{ENCODING_PLAIN_UTF8, ENCODING_RAW_DEFLATE};
pub(crate) use storage::schema::unix_timestamp_secs;
pub use types::{
    CacheLookup, CacheStats, DEFAULT_MAX_CACHE_BYTES, DEFAULT_MAX_IMAGE_CACHE_BYTES,
    DEFAULT_MAX_METADATA_CACHE_BYTES, EvictionReport, ImageCacheRecord, MetadataEntry,
    MetadataMeta, MetadataWriteItem,
};

//! 远程缓存公共类型与新鲜度判定辅助函数。

use std::time::Duration;

/// 远程缓存默认总容量上限（128 MiB）。
pub const DEFAULT_MAX_CACHE_BYTES: u64 = 128 * 1024 * 1024;

/// 元数据缓存默认分项容量上限（32 MiB）。
pub const DEFAULT_MAX_METADATA_CACHE_BYTES: u64 = 32 * 1024 * 1024;

/// 图片缓存默认分项容量上限（96 MiB）。
pub const DEFAULT_MAX_IMAGE_CACHE_BYTES: u64 = 96 * 1024 * 1024;

pub use crate::cache::policy::{
    CATEGORY_HASH_MISS, CATEGORY_LOADER_LIST, CATEGORY_PROJECT, CATEGORY_SEARCH, CATEGORY_VERSIONS,
    CategoryPolicy, EVICTION_LOW_WATERMARK_PERCENT, EvictionPriority, HARD_TTL_DEFAULT,
    HARD_TTL_HASH_MISS, HARD_TTL_LOADER_LIST, HARD_TTL_PROJECT, HARD_TTL_SEARCH, HARD_TTL_VERSIONS,
    KNOWN_METADATA_CATEGORIES, MAX_SINGLE_METADATA_ENTRY_BYTES, MAX_VERSIONS_ENTRIES,
    SOFT_TTL_HASH_MISS, policy_for_category,
};

/// SWR（Stale-While-Revalidate）缓存查询结果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CacheLookup<T> {
    /// 命中且未超过软过期阈值（可直接返回，无需刷新）。
    Fresh(T),
    /// 命中但已超过软过期阈值（可先返回旧值，同时后台校验刷新）。
    Stale(T),
    /// 未命中缓存。
    Miss,
}

impl<T> CacheLookup<T> {
    /// 若命中（`Fresh` 或 `Stale`），返回内部值的引用。
    pub fn value(&self) -> Option<&T> {
        match self {
            Self::Fresh(v) | Self::Stale(v) => Some(v),
            Self::Miss => None,
        }
    }

    /// 将命中结果消耗并转为 `Option<T>`。
    pub fn into_value(self) -> Option<T> {
        match self {
            Self::Fresh(v) | Self::Stale(v) => Some(v),
            Self::Miss => None,
        }
    }

    /// 判断是否为 `Fresh` 命中。
    pub fn is_fresh(&self) -> bool {
        matches!(self, Self::Fresh(_))
    }

    /// 判断是否为 `Stale` 命中。
    pub fn is_stale(&self) -> bool {
        matches!(self, Self::Stale(_))
    }

    /// 判断是否为 `Miss`。
    pub fn is_miss(&self) -> bool {
        matches!(self, Self::Miss)
    }
}

/// `metadata_cache` 表中的单条元数据缓存记录。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MetadataEntry {
    /// 缓存主键（如 `modrinth:project:<id>`）。
    pub cache_key: String,
    /// 缓存分类（如 `modrinth:search`、`modrinth:project`）。
    pub category: String,
    /// 序列化的 JSON 或文本载荷。
    pub payload: String,
    /// 可选的 HTTP `ETag` 响应头。
    pub etag: Option<String>,
    /// 可选的 HTTP `Last-Modified` 响应头。
    pub last_modified: Option<String>,
    /// 最近一次拉取或 304 校验成功的 Unix 秒级时间戳。
    pub fetched_at: i64,
    /// 最近一次访问的 Unix 秒级时间戳（供 LRU 淘汰使用）。
    pub last_accessed_at: i64,
    /// 实际落盘载荷字节大小（压缩存储时为压缩后 BLOB 字节数）。
    pub size_bytes: u64,
    /// 原始未压缩 UTF-8 载荷字节大小。
    pub raw_size_bytes: u64,
}

/// 元数据缓存的轻量元信息（不含载荷本体，用于快速预检与条件请求复用）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MetadataMeta {
    /// 最近一次拉取或 304 校验成功的 Unix 秒级时间戳。
    pub fetched_at: i64,
    /// 可选的 HTTP `ETag` 响应头。
    pub etag: Option<String>,
    /// 可选的 HTTP `Last-Modified` 响应头。
    pub last_modified: Option<String>,
}

/// 单事务批量写入元数据缓存时的待写入条目。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MetadataWriteItem<'a> {
    /// 缓存主键（如 `modrinth:project:<id>`）。
    pub key: &'a str,
    /// 缓存分类（如 `modrinth:project`、`modrinth:hash_miss`）。
    pub category: &'a str,
    /// 原始 UTF-8 元数据载荷。
    pub payload: &'a str,
    /// 可选的 HTTP `ETag` 响应头。
    pub etag: Option<&'a str>,
    /// 可选的 HTTP `Last-Modified` 响应头。
    pub last_modified: Option<&'a str>,
}

/// `image_cache` 表中的单条图片元数据记录（仅存相对路径与尺寸，不存二进制 BLOB）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImageCacheRecord {
    /// 源 URL 的 SHA-256 十六进制小写摘要。
    pub url_hash: String,
    /// 原始图片 URL。
    pub source_url: String,
    /// 相对于 `images_dir` 的落盘路径（如 `ab/<hash>.webp`）。
    pub rel_path: String,
    /// 转码后的图片宽度（像素）。
    pub width: u32,
    /// 转码后的图片高度（像素）。
    pub height: u32,
    /// 落盘 WebP 文件字节大小。
    pub size_bytes: u64,
    /// 可选的 HTTP `ETag` 响应头。
    pub etag: Option<String>,
    /// 最近一次拉取成功的 Unix 秒级时间戳。
    pub fetched_at: i64,
    /// 最近一次访问的 Unix 秒级时间戳（供 LRU 淘汰使用）。
    pub last_accessed_at: i64,
    /// 图标是否需要纯白底色衬托（`None` 表示 v1 存量记录尚未计算）。
    pub light_backdrop: Option<bool>,
}

/// 远程缓存占用统计快照。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CacheStats {
    /// 元数据缓存条目数。
    pub metadata_count: u64,
    /// 元数据缓存实际落盘载荷总字节数（压缩后）。
    pub metadata_bytes: u64,
    /// 元数据缓存原始未压缩载荷总字节数。
    pub metadata_raw_bytes: u64,
    /// 图片缓存条目数。
    pub image_count: u64,
    /// 图片缓存总字节数。
    pub image_bytes: u64,
    /// 元数据落盘载荷与图片缓存总占用字节数。
    pub total_bytes: u64,
    /// 数据库文件在磁盘上的实际总字节数（`remote_cache.db` + `-wal` + `-shm`，内存模式为 0）。
    pub db_disk_bytes: u64,
    /// 磁盘实际总占用字节数（`db_disk_bytes + image_bytes`）。
    pub total_disk_bytes: u64,
}

/// 单次 LRU 配额淘汰执行报告。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct EvictionReport {
    /// 被淘汰的元数据条目数量。
    pub evicted_metadata: usize,
    /// 被淘汰的图片条目数量。
    pub evicted_images: usize,
    /// 本次淘汰释放的总字节数。
    pub freed_bytes: u64,
}

/// 判断缓存条目在给定 `soft_ttl` 下是否仍处于 `Fresh` 状态。
pub(crate) fn is_fresh(fetched_at: i64, now: i64, soft_ttl: Duration) -> bool {
    if soft_ttl.is_zero() {
        return false;
    }
    let age_secs = now.saturating_sub(fetched_at).max(0) as u64;
    age_secs < soft_ttl.as_secs()
}

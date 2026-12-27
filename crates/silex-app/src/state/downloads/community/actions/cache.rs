//! Modrinth 搜索与项目详情 SWR 本地缓存键规范化与 JSON 读写工具。

use std::sync::Arc;
use std::time::Duration;

use silex_content::cache::{CacheLookup, RemoteCache, url_hash};
use silex_content::modrinth::{CacheValidators, SearchQuery};

/// 携带 HTTP 验证器元信息的反序列化缓存条目。
#[derive(Debug, Clone)]
pub(crate) struct CachedJson<T> {
    /// 反序列化后的缓存数据。
    pub value: T,
    /// 关联的 HTTP `ETag` / `Last-Modified` 验证器。
    pub validators: CacheValidators,
}

pub(super) const SEARCH_CACHE_CATEGORY: &str = "modrinth:search";
pub(super) const PROJECT_CACHE_CATEGORY: &str = "modrinth:project";
pub(crate) const VERSIONS_CACHE_CATEGORY: &str = "modrinth:versions";

pub(super) const SEARCH_SOFT_TTL: Duration = Duration::from_secs(10 * 60);
pub(super) const PROJECT_SOFT_TTL: Duration = Duration::from_secs(60 * 60);
pub(crate) const VERSIONS_SOFT_TTL: Duration = Duration::from_secs(30 * 60);

/// 构建确定性规范化 Modrinth 搜索缓存键：`modrinth:search:<sha256>`。
pub(super) fn canonical_search_cache_key(query: &SearchQuery) -> String {
    let q = query.query.as_deref().map(str::trim).unwrap_or("");
    let project_type = query.project_type.map(|t| t.as_str()).unwrap_or("");

    let mut game_versions: Vec<&str> = query
        .game_versions
        .iter()
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .collect();
    game_versions.sort_unstable();
    game_versions.dedup();

    let mut loaders: Vec<String> = query
        .loaders
        .iter()
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| !s.is_empty())
        .collect();
    loaders.sort_unstable();
    loaders.dedup();

    let mut categories: Vec<&str> = query
        .categories
        .iter()
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .collect();
    categories.sort_unstable();
    categories.dedup();

    let mut extra_facets: Vec<Vec<&str>> = query
        .extra_facets
        .iter()
        .map(|group| {
            let mut cleaned: Vec<&str> = group
                .iter()
                .map(|s| s.trim())
                .filter(|s| !s.is_empty())
                .collect();
            cleaned.sort_unstable();
            cleaned.dedup();
            cleaned
        })
        .filter(|g| !g.is_empty())
        .collect();
    extra_facets.sort();
    extra_facets.dedup();

    let canonical = format!(
        "q={q}\npt={project_type}\ngv={}\nld={}\ncat={}\nef={extra_facets:?}\nidx={}\noff={}\nlim={}",
        game_versions.join(","),
        loaders.join(","),
        categories.join(","),
        query.index.as_str(),
        query.offset,
        query.effective_limit(),
    );
    format!("modrinth:search:{}", url_hash(&canonical))
}

/// 构造 Modrinth 项目详情缓存键。
pub(crate) fn project_cache_key(project_id: &str) -> String {
    format!("modrinth:project:{project_id}")
}

/// 构造 Modrinth 项目版本列表缓存键。
pub(crate) fn versions_cache_key(project_id: &str) -> String {
    format!("modrinth:versions:{project_id}")
}

/// 将可序列化值写入本地元数据缓存。
pub(crate) fn cache_put_json<T: serde::Serialize>(
    cache: &Option<Arc<RemoteCache>>,
    key: &str,
    category: &str,
    value: &T,
) {
    cache_put_json_with_validators(cache, key, category, value, &CacheValidators::default());
}

/// 将可序列化值与 HTTP 条件验证器（`ETag` / `Last-Modified`）一并写入本地元数据缓存。
pub(crate) fn cache_put_json_with_validators<T: serde::Serialize>(
    cache: &Option<Arc<RemoteCache>>,
    key: &str,
    category: &str,
    value: &T,
    validators: &CacheValidators,
) {
    if let Some(cache) = cache
        && let Ok(payload) = serde_json::to_string(value)
        && let Err(err) = cache.put_metadata(
            key,
            category,
            &payload,
            validators.etag.as_deref(),
            validators.last_modified.as_deref(),
        )
    {
        tracing::warn!(%err, key, "failed to write modrinth metadata to remote_cache");
    }
}

/// 在收到 HTTP `304 Not Modified` 后刷新元数据缓存时间戳与可选验证器。
pub(crate) fn cache_touch_revalidated(
    cache: &Option<Arc<RemoteCache>>,
    key: &str,
    etag: Option<&str>,
    last_modified: Option<&str>,
) {
    if let Some(cache) = cache
        && let Err(err) = cache.touch_metadata_revalidated(key, etag, last_modified)
    {
        tracing::warn!(%err, key, "failed to touch revalidated modrinth metadata in remote_cache");
    }
}

/// 从本地元数据缓存读取并反序列化 JSON 值。
pub(crate) fn cache_get_json<T: serde::de::DeserializeOwned>(
    cache: &Option<Arc<RemoteCache>>,
    key: &str,
    soft_ttl: Duration,
) -> CacheLookup<T> {
    match cache_get_json_with_meta(cache, key, soft_ttl) {
        CacheLookup::Fresh(cached) => CacheLookup::Fresh(cached.value),
        CacheLookup::Stale(cached) => CacheLookup::Stale(cached.value),
        CacheLookup::Miss => CacheLookup::Miss,
    }
}

/// 从本地元数据缓存读取并反序列化 JSON 值，同时返回其 `ETag` / `Last-Modified` 验证器。
pub(crate) fn cache_get_json_with_meta<T: serde::de::DeserializeOwned>(
    cache: &Option<Arc<RemoteCache>>,
    key: &str,
    soft_ttl: Duration,
) -> CacheLookup<CachedJson<T>> {
    let Some(cache) = cache else {
        return CacheLookup::Miss;
    };
    let Ok(lookup) = cache.get_metadata(key, soft_ttl) else {
        return CacheLookup::Miss;
    };
    match lookup {
        CacheLookup::Fresh(entry) => serde_json::from_str::<T>(&entry.payload)
            .map(|value| {
                CacheLookup::Fresh(CachedJson {
                    value,
                    validators: CacheValidators {
                        etag: entry.etag,
                        last_modified: entry.last_modified,
                    },
                })
            })
            .unwrap_or(CacheLookup::Miss),
        CacheLookup::Stale(entry) => serde_json::from_str::<T>(&entry.payload)
            .map(|value| {
                CacheLookup::Stale(CachedJson {
                    value,
                    validators: CacheValidators {
                        etag: entry.etag,
                        last_modified: entry.last_modified,
                    },
                })
            })
            .unwrap_or(CacheLookup::Miss),
        CacheLookup::Miss => CacheLookup::Miss,
    }
}

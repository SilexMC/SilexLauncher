//! Modrinth 搜索与项目详情 SWR 本地缓存键规范化与 JSON 读写工具。

use std::sync::Arc;
use std::time::Duration;

use silex_content::cache::{CacheLookup, MetadataMeta, MetadataWriteItem, RemoteCache, url_hash};
use silex_content::modrinth::{
    CacheValidators, ProjectDetail, ProjectType, ProjectVersion, SearchQuery,
    strip_versions_changelog,
};

/// 携带 HTTP 验证器元信息的反序列化缓存条目。
#[derive(Debug, Clone)]
pub struct CachedJson<T> {
    /// 反序列化后的缓存数据。
    pub value: T,
    /// 关联的 HTTP `ETag` / `Last-Modified` 验证器。
    pub validators: CacheValidators,
}

pub(in crate::features::community::core) const SEARCH_CACHE_CATEGORY: &str = "modrinth:search";
/// Modrinth 项目详情缓存分类键。
pub const PROJECT_CACHE_CATEGORY: &str = "modrinth:project";
pub(crate) const VERSIONS_CACHE_CATEGORY: &str = "modrinth:versions";

pub(in crate::features::community::core) const SEARCH_SOFT_TTL: Duration =
    Duration::from_secs(10 * 60);
/// Modrinth 项目详情缓存软 TTL。
pub const PROJECT_SOFT_TTL: Duration = Duration::from_secs(60 * 60);
/// Modrinth 版本列表缓存软 TTL。
pub const VERSIONS_SOFT_TTL: Duration = Duration::from_secs(30 * 60);

/// 构建确定性规范化 Modrinth 搜索缓存键：`modrinth:search:<sha256>`。
pub(in crate::features::community::core) fn canonical_search_cache_key(
    query: &SearchQuery,
) -> String {
    let q = query.query.as_deref().map(str::trim).unwrap_or("");
    let project_type = query.project_type.map(ProjectType::as_str).unwrap_or("");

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

pub use crate::app::services::project_cache_key;

/// 构造 Modrinth 项目版本列表缓存键。
pub fn versions_cache_key(project_id: &str) -> String {
    format!("modrinth:versions:{project_id}")
}

/// 将可序列化值写入本地元数据缓存。
pub fn cache_put_json<T: serde::Serialize>(
    cache: &Option<Arc<RemoteCache>>,
    key: &str,
    category: &str,
    value: &T,
) {
    cache_put_json_with_validators(cache, key, category, value, &CacheValidators::default());
}

/// 将可序列化值与 HTTP 条件验证器（`ETag` / `Last-Modified`）一并写入本地元数据缓存。
pub(crate) fn cache_put_json_with_validators<T: serde::Serialize + ?Sized>(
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

/// 使用 `RemoteCache::peek_metadata_meta` 做零反序列化、零解压新鲜度预检。
pub fn cache_peek_metadata(
    cache: &Option<Arc<RemoteCache>>,
    key: &str,
    soft_ttl: Duration,
) -> CacheLookup<MetadataMeta> {
    let Some(cache) = cache else {
        return CacheLookup::Miss;
    };
    cache
        .peek_metadata_meta(key, soft_ttl)
        .unwrap_or(CacheLookup::Miss)
}

/// 单事务批量将多条项目详情写入本地元数据缓存（`RemoteCache::put_metadata_batch`）。
pub fn cache_put_projects_batch<T: std::borrow::Borrow<ProjectDetail>>(
    cache: &Option<Arc<RemoteCache>>,
    projects: &[T],
) {
    let Some(cache) = cache else {
        return;
    };
    if projects.is_empty() {
        return;
    }
    let mut prepared: Vec<(String, String)> = Vec::with_capacity(projects.len());
    for item in projects {
        let proj = item.borrow();
        if let Ok(payload) = serde_json::to_string(proj) {
            prepared.push((project_cache_key(&proj.id), payload));
        }
    }
    if prepared.is_empty() {
        return;
    }
    let items: Vec<MetadataWriteItem<'_>> = prepared
        .iter()
        .map(|(key, payload)| MetadataWriteItem {
            key: key.as_str(),
            category: PROJECT_CACHE_CATEGORY,
            payload: payload.as_str(),
            etag: None,
            last_modified: None,
        })
        .collect();
    if let Err(err) = cache.put_metadata_batch(&items) {
        tracing::warn!(
            %err,
            count = items.len(),
            "failed to batch write modrinth project metadata to remote_cache"
        );
    }
}

/// 单事务将项目详情与版本列表一并落盘到 `RemoteCache`（落盘前防御性清空版本 `changelog`）。
pub fn cache_put_project_bundle(
    cache: &Option<Arc<RemoteCache>>,
    project_id: &str,
    detail: &ProjectDetail,
    proj_validators: &CacheValidators,
    versions: &[ProjectVersion],
    vers_validators: &CacheValidators,
) {
    let Some(cache) = cache else {
        return;
    };
    let Ok(proj_payload) = serde_json::to_string(detail) else {
        return;
    };
    let vers_payload = if versions.iter().any(|v| v.changelog.is_some()) {
        let mut stripped = versions.to_vec();
        strip_versions_changelog(&mut stripped);
        let Ok(payload) = serde_json::to_string(&stripped) else {
            return;
        };
        payload
    } else {
        let Ok(payload) = serde_json::to_string(versions) else {
            return;
        };
        payload
    };

    let proj_key = project_cache_key(project_id);
    let vers_key = versions_cache_key(project_id);
    let canonical_proj_key =
        (detail.id != project_id && !detail.id.is_empty()).then(|| project_cache_key(&detail.id));

    let mut items = Vec::with_capacity(3);
    items.push(MetadataWriteItem {
        key: proj_key.as_str(),
        category: PROJECT_CACHE_CATEGORY,
        payload: proj_payload.as_str(),
        etag: proj_validators.etag.as_deref(),
        last_modified: proj_validators.last_modified.as_deref(),
    });
    if let Some(ref canonical_key) = canonical_proj_key {
        items.push(MetadataWriteItem {
            key: canonical_key.as_str(),
            category: PROJECT_CACHE_CATEGORY,
            payload: proj_payload.as_str(),
            etag: proj_validators.etag.as_deref(),
            last_modified: proj_validators.last_modified.as_deref(),
        });
    }
    items.push(MetadataWriteItem {
        key: vers_key.as_str(),
        category: VERSIONS_CACHE_CATEGORY,
        payload: vers_payload.as_str(),
        etag: vers_validators.etag.as_deref(),
        last_modified: vers_validators.last_modified.as_deref(),
    });

    if let Err(err) = cache.put_metadata_batch(&items) {
        tracing::warn!(
            %err,
            project_id,
            "failed to batch write modrinth project bundle to remote_cache"
        );
    }
}

/// 单侧远程缓存拉取结果的持久化状态。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum BundleCacheStatus {
    /// 未触发网络变更（无需落盘）。
    Unchanged,
    /// 拉取到新内容（需写入缓存）。
    Modified,
    /// 命中 HTTP 304（仅刷新验证器时间戳）。
    NotModified,
}

/// 并发拉取项目详情与版本列表后的按需写盘/304 刷新任务。
pub(crate) struct BundlePersistTask {
    pub(crate) cache: Option<Arc<RemoteCache>>,
    pub(crate) project_id: String,
    pub(crate) proj_key: String,
    pub(crate) vers_key: String,
    pub(crate) detail: Arc<ProjectDetail>,
    pub(crate) proj_status: BundleCacheStatus,
    pub(crate) versions: Arc<[ProjectVersion]>,
    pub(crate) vers_status: BundleCacheStatus,
    pub(crate) proj_validators: CacheValidators,
    pub(crate) vers_validators: CacheValidators,
}

/// 在阻塞线程中按变更状态执行单事务落盘、单侧更新或 304 验证器刷新，并归还验证器避免调用方克隆。
pub(crate) fn persist_bundle_blocking(t: BundlePersistTask) -> (CacheValidators, CacheValidators) {
    if t.proj_status == BundleCacheStatus::Modified && t.vers_status == BundleCacheStatus::Modified
    {
        cache_put_project_bundle(
            &t.cache,
            &t.project_id,
            &t.detail,
            &t.proj_validators,
            &t.versions,
            &t.vers_validators,
        );
        return (t.proj_validators, t.vers_validators);
    }
    match t.proj_status {
        BundleCacheStatus::Modified => {
            let pv = &t.proj_validators;
            cache_put_json_with_validators(
                &t.cache,
                &t.proj_key,
                PROJECT_CACHE_CATEGORY,
                t.detail.as_ref(),
                pv,
            );
            if t.detail.id != t.project_id && !t.detail.id.is_empty() {
                let key = project_cache_key(&t.detail.id);
                cache_put_json_with_validators(
                    &t.cache,
                    &key,
                    PROJECT_CACHE_CATEGORY,
                    t.detail.as_ref(),
                    pv,
                );
            }
        }
        BundleCacheStatus::NotModified => {
            let etag = t.proj_validators.etag.as_deref();
            let lm = t.proj_validators.last_modified.as_deref();
            cache_touch_revalidated(&t.cache, &t.proj_key, etag, lm);
            if t.detail.id != t.project_id && !t.detail.id.is_empty() {
                cache_touch_revalidated(&t.cache, &project_cache_key(&t.detail.id), etag, lm);
            }
        }
        BundleCacheStatus::Unchanged => {}
    }
    match t.vers_status {
        BundleCacheStatus::Modified => {
            cache_put_json_with_validators(
                &t.cache,
                &t.vers_key,
                VERSIONS_CACHE_CATEGORY,
                t.versions.as_ref(),
                &t.vers_validators,
            );
        }
        BundleCacheStatus::NotModified => {
            cache_touch_revalidated(
                &t.cache,
                &t.vers_key,
                t.vers_validators.etag.as_deref(),
                t.vers_validators.last_modified.as_deref(),
            );
        }
        BundleCacheStatus::Unchanged => {}
    }
    (t.proj_validators, t.vers_validators)
}

/// 离线或全镜像失败时忽略软 TTL，兜底读取本地已有缓存（Stale-If-Error）。
pub fn cache_get_json_stale_fallback<T: serde::de::DeserializeOwned>(
    cache: &Option<Arc<RemoteCache>>,
    key: &str,
) -> Option<T> {
    let cache = cache.as_ref()?;
    let entry = cache.get_metadata(key, Duration::MAX).ok()?.into_value()?;
    serde_json::from_str::<T>(&entry.payload).ok()
}

/// 从本地元数据缓存读取并反序列化 JSON 值，同时返回其 `ETag` / `Last-Modified` 验证器。
pub fn cache_get_json_with_meta<T: serde::de::DeserializeOwned>(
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

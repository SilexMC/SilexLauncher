//! Modrinth 项目详情与版本列表的条件请求、单事务落盘与离线陈旧降级（Stale-If-Error）逻辑。

use std::ops::AsyncFnOnce;
use std::sync::Arc;

use silex_content::cache::{CacheLookup, RemoteCache};
use silex_content::modrinth::{
    CacheValidators, ConditionalResponse, ListVersionsQuery, ModrinthClient, ProjectDetail,
    ProjectVersion, strip_versions_changelog,
};
use silex_core::net::MirrorProvider;
use tokio_util::sync::CancellationToken;

use crate::features::community::core::store::cache::{
    BundleCacheStatus, BundlePersistTask, CachedJson, cache_get_json_stale_fallback,
    persist_bundle_blocking,
};
use crate::features::community::core::store::l1_cache::L1Entry;

/// 本地缓存槽位状态，用于驱动条件校验（ETag / Last-Modified）与短路复用。
pub enum CachedSlot<T: ?Sized> {
    /// 缓存命中且仍在软 TTL 内，可直接复用。
    Fresh(CachedJson<Arc<T>>),
    /// 缓存已超过软 TTL，需携带校验头发起条件请求。
    Stale(CachedJson<Arc<T>>),
    /// 缓存未命中，需全量拉取。
    Miss,
}

impl<T: ?Sized> CachedSlot<T> {
    /// 借用槽位中的共享缓存条目（Fresh 或 Stale）。
    pub(crate) fn cached(&self) -> Option<&CachedJson<Arc<T>>> {
        match self {
            Self::Fresh(c) | Self::Stale(c) => Some(c),
            Self::Miss => None,
        }
    }

    fn from_lookup<U>(lookup: CacheLookup<U>, map: impl FnOnce(U) -> CachedJson<Arc<T>>) -> Self {
        match lookup {
            CacheLookup::Fresh(u) => Self::Fresh(map(u)),
            CacheLookup::Stale(u) => Self::Stale(map(u)),
            CacheLookup::Miss => Self::Miss,
        }
    }
}

impl<T> From<CacheLookup<CachedJson<T>>> for CachedSlot<T> {
    fn from(lookup: CacheLookup<CachedJson<T>>) -> Self {
        Self::from_lookup(lookup, |c| CachedJson {
            value: Arc::new(c.value),
            validators: c.validators,
        })
    }
}

impl<T> From<CacheLookup<CachedJson<Vec<T>>>> for CachedSlot<[T]> {
    fn from(lookup: CacheLookup<CachedJson<Vec<T>>>) -> Self {
        Self::from_lookup(lookup, |c| CachedJson {
            value: Arc::from(c.value),
            validators: c.validators,
        })
    }
}

impl<T: ?Sized> From<CacheLookup<L1Entry<T>>> for CachedSlot<T> {
    fn from(lookup: CacheLookup<L1Entry<T>>) -> Self {
        Self::from_lookup(lookup, |e| CachedJson {
            value: e.value,
            validators: e.validators,
        })
    }
}

/// 并发拉取项目详情与版本列表的请求参数包。
pub struct ProjectBundleRequest {
    /// HTTP 客户端。
    pub http_client: reqwest::Client,
    /// 镜像提供器。
    pub mirror: Arc<dyn MirrorProvider>,
    /// 远端缓存句柄。
    pub remote_cache: Option<Arc<RemoteCache>>,
    /// 项目 ID。
    pub project_id: String,
    /// 项目详情缓存键。
    pub proj_key: String,
    /// 版本列表缓存键。
    pub vers_key: String,
    /// 项目详情缓存槽位。
    pub proj_slot: CachedSlot<ProjectDetail>,
    /// 版本列表缓存槽位。
    pub vers_slot: CachedSlot<[ProjectVersion]>,
    /// 是否允许将拉取结果或 304 校验刷新持久化到 SQLite（悬停预取必须为 `false`）。
    pub persist_to_disk: bool,
    /// 取消令牌。
    pub cancel: CancellationToken,
}

/// 并发拉取项目详情与版本列表后的汇总结果。
pub struct ProjectBundleResult {
    /// 拉取到的项目详情（共享引用，供 L1 / L2 / UI 零深拷贝透传）。
    pub detail: Arc<ProjectDetail>,
    /// 拉取到的版本列表（共享引用，供 L1 / L2 / UI 零深拷贝透传）。
    pub versions: Arc<[ProjectVersion]>,
    /// 项目详情验证器。
    pub proj_validators: CacheValidators,
    /// 版本列表验证器。
    pub vers_validators: CacheValidators,
    /// 是否有实际变更。
    pub any_changed: bool,
}

enum FetchOutcome<T: ?Sized> {
    FromFresh(CachedJson<Arc<T>>),
    NotModified(CachedJson<Arc<T>>),
    Modified(CachedJson<Arc<T>>),
    StaleFallback(CachedJson<Arc<T>>),
}

impl<T: ?Sized> FetchOutcome<T> {
    fn is_modified(&self) -> bool {
        matches!(self, Self::Modified(_))
    }

    fn is_not_modified(&self) -> bool {
        matches!(self, Self::NotModified(_))
    }

    fn into_cached(self) -> CachedJson<Arc<T>> {
        match self {
            Self::FromFresh(c)
            | Self::NotModified(c)
            | Self::Modified(c)
            | Self::StaleFallback(c) => c,
        }
    }
}

fn merge_validators(
    base: CacheValidators,
    etag: Option<String>,
    last_modified: Option<String>,
) -> CacheValidators {
    CacheValidators {
        etag: etag.or(base.etag),
        last_modified: last_modified.or(base.last_modified),
    }
}

async fn stale_fallback_async<T: serde::de::DeserializeOwned + Send + 'static>(
    remote_cache: &Option<Arc<RemoteCache>>,
    key: &str,
) -> Option<T> {
    let cache = remote_cache.as_ref().map(Arc::clone);
    let key = key.to_owned();
    tokio::task::spawn_blocking(move || cache_get_json_stale_fallback::<T>(&cache, &key))
        .await
        .ok()
        .flatten()
}

struct SlotFetchContext<'a> {
    remote_cache: &'a Option<Arc<RemoteCache>>,
    project_id: &'a str,
    cache_key: &'a str,
    kind: &'a str,
}

/// 通用条件请求执行器：覆盖 Fresh 短路、Stale 304 校验、Modified 包装与 Stale-If-Error 降级。
async fn resolve_slot<Raw, T, F, W>(
    ctx: SlotFetchContext<'_>,
    slot: CachedSlot<T>,
    fetch: F,
    wrap: W,
) -> silex_content::Result<FetchOutcome<T>>
where
    Raw: serde::de::DeserializeOwned + Send + 'static,
    T: ?Sized,
    F: AsyncFnOnce(Option<&CacheValidators>) -> silex_content::Result<ConditionalResponse<Raw>>,
    W: FnOnce(Raw) -> Arc<T>,
{
    let SlotFetchContext {
        remote_cache,
        project_id,
        cache_key,
        kind,
    } = ctx;
    let make_modified = |value: Raw, etag, last_modified, wrap: W| {
        FetchOutcome::Modified(CachedJson {
            value: wrap(value),
            validators: CacheValidators {
                etag,
                last_modified,
            },
        })
    };
    match slot {
        CachedSlot::Fresh(cached) => Ok(FetchOutcome::FromFresh(cached)),
        CachedSlot::Stale(stale) => match fetch(Some(&stale.validators)).await {
            Ok(ConditionalResponse::NotModified {
                etag,
                last_modified,
            }) => Ok(FetchOutcome::NotModified(CachedJson {
                value: stale.value,
                validators: merge_validators(stale.validators, etag, last_modified),
            })),
            Ok(ConditionalResponse::Modified {
                value,
                etag,
                last_modified,
            }) => Ok(make_modified(value, etag, last_modified, wrap)),
            Err(err) if err.is_cancelled() => Err(err),
            Err(err) => {
                tracing::warn!(%err, project_id, kind, "modrinth fetch failed; falling back to stale cache");
                Ok(FetchOutcome::StaleFallback(stale))
            }
        },
        CachedSlot::Miss => match fetch(None).await {
            Ok(ConditionalResponse::Modified {
                value,
                etag,
                last_modified,
            }) => Ok(make_modified(value, etag, last_modified, wrap)),
            Ok(ConditionalResponse::NotModified { .. }) => {
                Err(silex_content::ContentError::ModrinthApi {
                    status: Some(304),
                    url: project_id.to_owned(),
                    detail: format!("unexpected 304 Not Modified without cached {kind}"),
                })
            }
            Err(err) if err.is_cancelled() => Err(err),
            Err(err) => {
                if let Some(fallback) = stale_fallback_async::<Raw>(remote_cache, cache_key).await {
                    tracing::warn!(%err, project_id, kind, "modrinth fetch failed; using local stale fallback");
                    Ok(FetchOutcome::StaleFallback(CachedJson {
                        value: wrap(fallback),
                        validators: CacheValidators::default(),
                    }))
                } else {
                    Err(err)
                }
            }
        },
    }
}

/// 并发拉取项目详情与全量版本列表（按需走条件校验、Stale-If-Error 降级与可选单事务落盘）。
pub async fn fetch_project_bundle(
    req: ProjectBundleRequest,
) -> silex_content::Result<ProjectBundleResult> {
    let ProjectBundleRequest {
        http_client,
        mirror,
        remote_cache,
        project_id,
        proj_key,
        vers_key,
        proj_slot,
        vers_slot,
        persist_to_disk,
        cancel,
    } = req;
    let api = ModrinthClient::new(http_client).with_mirror_provider(mirror);
    let query = ListVersionsQuery::without_changelog();
    let proj_cancel = cancel.clone();

    let (proj_res, vers_res) = tokio::join!(
        resolve_slot::<ProjectDetail, _, _, _>(
            SlotFetchContext {
                remote_cache: &remote_cache,
                project_id: &project_id,
                cache_key: &proj_key,
                kind: "project",
            },
            proj_slot,
            async |v| api
                .get_project_conditional(project_id.as_str(), v, proj_cancel)
                .await,
            Arc::new,
        ),
        resolve_slot::<Vec<ProjectVersion>, _, _, _>(
            SlotFetchContext {
                remote_cache: &remote_cache,
                project_id: &project_id,
                cache_key: &vers_key,
                kind: "versions",
            },
            vers_slot,
            async |v| {
                api.list_project_versions_conditional(project_id.as_str(), &query, v, cancel)
                    .await
            },
            |mut versions| {
                strip_versions_changelog(&mut versions);
                Arc::from(versions)
            },
        ),
    );
    let proj_outcome = proj_res?;
    let vers_outcome = vers_res?;

    let proj_status = if proj_outcome.is_modified() {
        BundleCacheStatus::Modified
    } else if proj_outcome.is_not_modified() {
        BundleCacheStatus::NotModified
    } else {
        BundleCacheStatus::Unchanged
    };
    let vers_status = if vers_outcome.is_modified() {
        BundleCacheStatus::Modified
    } else if vers_outcome.is_not_modified() {
        BundleCacheStatus::NotModified
    } else {
        BundleCacheStatus::Unchanged
    };
    let any_changed =
        proj_status == BundleCacheStatus::Modified || vers_status == BundleCacheStatus::Modified;

    let proj_cached = proj_outcome.into_cached();
    let vers_cached = vers_outcome.into_cached();

    let (proj_validators, vers_validators) = if persist_to_disk && remote_cache.is_some() {
        let task = BundlePersistTask {
            cache: remote_cache,
            project_id,
            proj_key,
            vers_key,
            detail: Arc::clone(&proj_cached.value),
            proj_status,
            versions: Arc::clone(&vers_cached.value),
            vers_status,
            proj_validators: proj_cached.validators,
            vers_validators: vers_cached.validators,
        };
        tokio::task::spawn_blocking(move || persist_bundle_blocking(task))
            .await
            .unwrap_or_default()
    } else {
        (proj_cached.validators, vers_cached.validators)
    };

    Ok(ProjectBundleResult {
        detail: proj_cached.value,
        versions: vers_cached.value,
        proj_validators,
        vers_validators,
        any_changed,
    })
}

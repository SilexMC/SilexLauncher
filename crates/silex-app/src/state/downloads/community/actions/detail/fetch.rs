//! Modrinth 项目详情与版本列表的条件请求、单事务落盘与离线陈旧降级（Stale-If-Error）逻辑。

use std::sync::Arc;

use silex_content::cache::{CacheLookup, RemoteCache};
use silex_content::modrinth::{
    CacheValidators, ConditionalResponse, ListVersionsQuery, ModrinthClient, ProjectDetail,
    ProjectVersion, strip_versions_changelog,
};
use silex_core::net::MirrorProvider;
use tokio_util::sync::CancellationToken;

use crate::state::downloads::community::actions::cache::{
    CachedJson, PROJECT_CACHE_CATEGORY, VERSIONS_CACHE_CATEGORY, cache_get_json_stale_fallback,
    cache_put_json_with_validators, cache_put_project_bundle, cache_touch_revalidated,
    project_cache_key,
};

/// 本地缓存槽位状态，用于驱动条件校验（ETag / Last-Modified）与短路复用。
pub(in crate::state::downloads::community::actions) enum CachedSlot<T> {
    /// 缓存命中且仍在软 TTL 内，可直接复用。
    Fresh(CachedJson<T>),
    /// 缓存已超过软 TTL，需携带校验头发起条件请求。
    Stale(CachedJson<T>),
    /// 缓存未命中，需全量拉取。
    Miss,
}

impl<T> From<CacheLookup<CachedJson<T>>> for CachedSlot<T> {
    fn from(lookup: CacheLookup<CachedJson<T>>) -> Self {
        match lookup {
            CacheLookup::Fresh(cached) => Self::Fresh(cached),
            CacheLookup::Stale(cached) => Self::Stale(cached),
            CacheLookup::Miss => Self::Miss,
        }
    }
}

/// 并发拉取项目详情与版本列表的请求参数包。
pub(in crate::state::downloads::community::actions) struct ProjectBundleRequest {
    pub(in crate::state::downloads::community::actions) http_client: reqwest::Client,
    pub(in crate::state::downloads::community::actions) mirror: Arc<dyn MirrorProvider>,
    pub(in crate::state::downloads::community::actions) remote_cache: Option<Arc<RemoteCache>>,
    pub(in crate::state::downloads::community::actions) project_id: String,
    pub(in crate::state::downloads::community::actions) proj_key: String,
    pub(in crate::state::downloads::community::actions) vers_key: String,
    pub(in crate::state::downloads::community::actions) proj_slot: CachedSlot<ProjectDetail>,
    pub(in crate::state::downloads::community::actions) vers_slot: CachedSlot<Vec<ProjectVersion>>,
    /// 是否允许将拉取结果或 304 校验刷新持久化到 SQLite（悬停预取必须为 `false`）。
    pub(in crate::state::downloads::community::actions) persist_to_disk: bool,
    pub(in crate::state::downloads::community::actions) cancel: CancellationToken,
}

/// 并发拉取项目详情与版本列表后的汇总结果。
pub(in crate::state::downloads::community::actions) struct ProjectBundleResult {
    pub(in crate::state::downloads::community::actions) detail: ProjectDetail,
    pub(in crate::state::downloads::community::actions) versions: Vec<ProjectVersion>,
    pub(in crate::state::downloads::community::actions) proj_validators: CacheValidators,
    pub(in crate::state::downloads::community::actions) vers_validators: CacheValidators,
    pub(in crate::state::downloads::community::actions) any_changed: bool,
}

enum FetchOutcome<T> {
    /// 来自 Fresh 缓存，未发起网络请求。
    FromFresh(CachedJson<T>),
    /// 远端返回 HTTP 304，内容未变更但验证器可能更新。
    NotModified(CachedJson<T>),
    /// 远端返回新内容。
    Modified(CachedJson<T>),
    /// 离线或全镜像失败时回退至本地陈旧缓存（Stale-If-Error）。
    StaleFallback(CachedJson<T>),
}

impl<T> FetchOutcome<T> {
    fn is_modified(&self) -> bool {
        matches!(self, Self::Modified(_))
    }

    fn is_not_modified(&self) -> bool {
        matches!(self, Self::NotModified(_))
    }

    fn into_cached(self) -> CachedJson<T> {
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

async fn fetch_project_detail(
    api: &ModrinthClient,
    remote_cache: &Option<Arc<RemoteCache>>,
    project_id: &str,
    proj_key: &str,
    proj_slot: CachedSlot<ProjectDetail>,
    cancel: CancellationToken,
) -> silex_content::Result<FetchOutcome<ProjectDetail>> {
    match proj_slot {
        CachedSlot::Fresh(cached) => Ok(FetchOutcome::FromFresh(cached)),
        CachedSlot::Stale(stale) => match api
            .get_project_conditional(project_id, Some(&stale.validators), cancel)
            .await
        {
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
            }) => Ok(FetchOutcome::Modified(CachedJson {
                value,
                validators: CacheValidators {
                    etag,
                    last_modified,
                },
            })),
            Err(err) if err.is_cancelled() => Err(err),
            Err(err) => {
                tracing::warn!(%err, project_id, "project detail fetch failed; falling back to stale cache");
                Ok(FetchOutcome::StaleFallback(stale))
            }
        },
        CachedSlot::Miss => match api.get_project_conditional(project_id, None, cancel).await {
            Ok(ConditionalResponse::Modified {
                value,
                etag,
                last_modified,
            }) => Ok(FetchOutcome::Modified(CachedJson {
                value,
                validators: CacheValidators {
                    etag,
                    last_modified,
                },
            })),
            Ok(ConditionalResponse::NotModified { .. }) => {
                Err(silex_content::ContentError::ModrinthApi {
                    status: Some(304),
                    url: project_id.to_owned(),
                    detail: "unexpected 304 Not Modified without cached project".to_owned(),
                })
            }
            Err(err) if err.is_cancelled() => Err(err),
            Err(err) => {
                if let Some(fallback) =
                    stale_fallback_async::<ProjectDetail>(remote_cache, proj_key).await
                {
                    tracing::warn!(%err, project_id, "project detail fetch failed; using local stale fallback");
                    Ok(FetchOutcome::StaleFallback(CachedJson {
                        value: fallback,
                        validators: CacheValidators::default(),
                    }))
                } else {
                    Err(err)
                }
            }
        },
    }
}

async fn fetch_project_versions(
    api: &ModrinthClient,
    remote_cache: &Option<Arc<RemoteCache>>,
    project_id: &str,
    vers_key: &str,
    vers_slot: CachedSlot<Vec<ProjectVersion>>,
    cancel: CancellationToken,
) -> silex_content::Result<FetchOutcome<Vec<ProjectVersion>>> {
    let query = ListVersionsQuery::without_changelog();
    match vers_slot {
        CachedSlot::Fresh(cached) => Ok(FetchOutcome::FromFresh(cached)),
        CachedSlot::Stale(stale) => match api
            .list_project_versions_conditional(project_id, &query, Some(&stale.validators), cancel)
            .await
        {
            Ok(ConditionalResponse::NotModified {
                etag,
                last_modified,
            }) => Ok(FetchOutcome::NotModified(CachedJson {
                value: stale.value,
                validators: merge_validators(stale.validators, etag, last_modified),
            })),
            Ok(ConditionalResponse::Modified {
                mut value,
                etag,
                last_modified,
            }) => {
                strip_versions_changelog(&mut value);
                Ok(FetchOutcome::Modified(CachedJson {
                    value,
                    validators: CacheValidators {
                        etag,
                        last_modified,
                    },
                }))
            }
            Err(err) if err.is_cancelled() => Err(err),
            Err(err) => {
                tracing::warn!(%err, project_id, "project versions fetch failed; falling back to stale cache");
                Ok(FetchOutcome::StaleFallback(stale))
            }
        },
        CachedSlot::Miss => match api
            .list_project_versions_conditional(project_id, &query, None, cancel)
            .await
        {
            Ok(ConditionalResponse::Modified {
                mut value,
                etag,
                last_modified,
            }) => {
                strip_versions_changelog(&mut value);
                Ok(FetchOutcome::Modified(CachedJson {
                    value,
                    validators: CacheValidators {
                        etag,
                        last_modified,
                    },
                }))
            }
            Ok(ConditionalResponse::NotModified { .. }) => {
                Err(silex_content::ContentError::ModrinthApi {
                    status: Some(304),
                    url: project_id.to_owned(),
                    detail: "unexpected 304 Not Modified without cached versions".to_owned(),
                })
            }
            Err(err) if err.is_cancelled() => Err(err),
            Err(err) => {
                if let Some(fallback) =
                    stale_fallback_async::<Vec<ProjectVersion>>(remote_cache, vers_key).await
                {
                    tracing::warn!(%err, project_id, "project versions fetch failed; using local stale fallback");
                    Ok(FetchOutcome::StaleFallback(CachedJson {
                        value: fallback,
                        validators: CacheValidators::default(),
                    }))
                } else {
                    Err(err)
                }
            }
        },
    }
}

async fn stale_fallback_async<T: serde::de::DeserializeOwned + Send + 'static>(
    remote_cache: &Option<Arc<RemoteCache>>,
    key: &str,
) -> Option<T> {
    let cache = remote_cache.clone();
    let key = key.to_owned();
    tokio::task::spawn_blocking(move || cache_get_json_stale_fallback::<T>(&cache, &key))
        .await
        .ok()
        .flatten()
}

/// 并发拉取项目详情与全量版本列表（按需走条件校验、Stale-If-Error 降级与可选单事务落盘）。
pub(in crate::state::downloads::community::actions) async fn fetch_project_bundle(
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

    let (proj_res, vers_res) = tokio::join!(
        fetch_project_detail(
            &api,
            &remote_cache,
            &project_id,
            &proj_key,
            proj_slot,
            cancel.clone(),
        ),
        fetch_project_versions(
            &api,
            &remote_cache,
            &project_id,
            &vers_key,
            vers_slot,
            cancel,
        ),
    );
    let proj_outcome = proj_res?;
    let vers_outcome = vers_res?;

    let proj_changed = proj_outcome.is_modified();
    let vers_changed = vers_outcome.is_modified();
    let proj_not_mod = proj_outcome.is_not_modified();
    let vers_not_mod = vers_outcome.is_not_modified();

    let proj_cached = proj_outcome.into_cached();
    let vers_cached = vers_outcome.into_cached();

    if persist_to_disk && remote_cache.is_some() {
        let cache = remote_cache.clone();
        let pid = project_id.clone();
        let pk = proj_key.clone();
        let vk = vers_key.clone();
        let detail_for_disk = proj_changed.then(|| proj_cached.value.clone());
        let detail_id = proj_cached.value.id.clone();
        let versions_for_disk = vers_changed.then(|| vers_cached.value.clone());
        let p_val = proj_cached.validators.clone();
        let v_val = vers_cached.validators.clone();

        let _ = tokio::task::spawn_blocking(move || {
            if let (Some(d), Some(v)) = (&detail_for_disk, &versions_for_disk) {
                cache_put_project_bundle(&cache, &pid, d, &p_val, v, &v_val);
                return;
            }
            if let Some(d) = &detail_for_disk {
                cache_put_json_with_validators(&cache, &pk, PROJECT_CACHE_CATEGORY, d, &p_val);
                if d.id != pid && !d.id.is_empty() {
                    cache_put_json_with_validators(
                        &cache,
                        &project_cache_key(&d.id),
                        PROJECT_CACHE_CATEGORY,
                        d,
                        &p_val,
                    );
                }
            } else if proj_not_mod {
                cache_touch_revalidated(
                    &cache,
                    &pk,
                    p_val.etag.as_deref(),
                    p_val.last_modified.as_deref(),
                );
                if detail_id != pid && !detail_id.is_empty() {
                    cache_touch_revalidated(
                        &cache,
                        &project_cache_key(&detail_id),
                        p_val.etag.as_deref(),
                        p_val.last_modified.as_deref(),
                    );
                }
            }
            if let Some(v) = &versions_for_disk {
                cache_put_json_with_validators(&cache, &vk, VERSIONS_CACHE_CATEGORY, v, &v_val);
            } else if vers_not_mod {
                cache_touch_revalidated(
                    &cache,
                    &vk,
                    v_val.etag.as_deref(),
                    v_val.last_modified.as_deref(),
                );
            }
        })
        .await;
    }

    Ok(ProjectBundleResult {
        detail: proj_cached.value,
        versions: vers_cached.value,
        proj_validators: proj_cached.validators,
        vers_validators: vers_cached.validators,
        any_changed: proj_changed || vers_changed,
    })
}

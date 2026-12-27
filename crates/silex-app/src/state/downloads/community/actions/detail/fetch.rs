//! Modrinth 项目详情与版本列表的条件请求与并发拉取逻辑。

use std::sync::Arc;

use silex_content::cache::{CacheLookup, RemoteCache};
use silex_content::modrinth::{
    CacheValidators, ConditionalResponse, ListVersionsQuery, ModrinthClient, ProjectDetail,
    ProjectVersion,
};
use silex_core::net::MirrorProvider;
use tokio_util::sync::CancellationToken;

use crate::state::downloads::community::actions::cache::{
    CachedJson, PROJECT_CACHE_CATEGORY, VERSIONS_CACHE_CATEGORY, cache_put_json_with_validators,
    cache_touch_revalidated, project_cache_key,
};

/// 本地缓存槽位状态，用于驱动条件校验（ETag / Last-Modified）与短路复用。
pub(in crate::state::downloads::community::actions) enum CachedSlot<T> {
    /// 缓存命中且仍在软 TTL 内，可直接复用。
    Fresh(T),
    /// 缓存已超过软 TTL，需携带校验头发起条件请求。
    Stale(CachedJson<T>),
    /// 缓存未命中，需全量拉取。
    Miss,
}

impl<T> From<CacheLookup<CachedJson<T>>> for CachedSlot<T> {
    fn from(lookup: CacheLookup<CachedJson<T>>) -> Self {
        match lookup {
            CacheLookup::Fresh(cached) => Self::Fresh(cached.value),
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
    pub(in crate::state::downloads::community::actions) cancel: CancellationToken,
}

/// 并发拉取项目详情与版本列表后的汇总结果。
pub(in crate::state::downloads::community::actions) struct ProjectBundleResult {
    pub(in crate::state::downloads::community::actions) detail: ProjectDetail,
    pub(in crate::state::downloads::community::actions) versions: Vec<ProjectVersion>,
    pub(in crate::state::downloads::community::actions) any_changed: bool,
}

async fn fetch_project_detail(
    api: &ModrinthClient,
    remote_cache: &Option<Arc<RemoteCache>>,
    project_id: &str,
    proj_key: &str,
    proj_slot: CachedSlot<ProjectDetail>,
    cancel: CancellationToken,
) -> silex_content::Result<(ProjectDetail, bool)> {
    match proj_slot {
        CachedSlot::Fresh(cached) => Ok((cached, false)),
        CachedSlot::Stale(stale) => match api
            .get_project_conditional(project_id, Some(&stale.validators), cancel)
            .await?
        {
            ConditionalResponse::NotModified {
                etag,
                last_modified,
            } => {
                cache_touch_revalidated(
                    remote_cache,
                    proj_key,
                    etag.as_deref(),
                    last_modified.as_deref(),
                );
                if stale.value.id != project_id {
                    cache_touch_revalidated(
                        remote_cache,
                        &project_cache_key(&stale.value.id),
                        etag.as_deref(),
                        last_modified.as_deref(),
                    );
                }
                Ok((stale.value, false))
            }
            ConditionalResponse::Modified {
                value,
                etag,
                last_modified,
            } => {
                let validators = CacheValidators {
                    etag,
                    last_modified,
                };
                cache_put_json_with_validators(
                    remote_cache,
                    proj_key,
                    PROJECT_CACHE_CATEGORY,
                    &value,
                    &validators,
                );
                if value.id != project_id {
                    cache_put_json_with_validators(
                        remote_cache,
                        &project_cache_key(&value.id),
                        PROJECT_CACHE_CATEGORY,
                        &value,
                        &validators,
                    );
                }
                Ok((value, true))
            }
        },
        CachedSlot::Miss => match api
            .get_project_conditional(project_id, None, cancel)
            .await?
        {
            ConditionalResponse::Modified {
                value,
                etag,
                last_modified,
            } => {
                let validators = CacheValidators {
                    etag,
                    last_modified,
                };
                cache_put_json_with_validators(
                    remote_cache,
                    proj_key,
                    PROJECT_CACHE_CATEGORY,
                    &value,
                    &validators,
                );
                if value.id != project_id {
                    cache_put_json_with_validators(
                        remote_cache,
                        &project_cache_key(&value.id),
                        PROJECT_CACHE_CATEGORY,
                        &value,
                        &validators,
                    );
                }
                Ok((value, true))
            }
            ConditionalResponse::NotModified { .. } => {
                Err(silex_content::ContentError::ModrinthApi {
                    status: Some(304),
                    url: project_id.to_owned(),
                    detail: "unexpected 304 Not Modified without cached project".to_owned(),
                })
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
) -> silex_content::Result<(Vec<ProjectVersion>, bool)> {
    match vers_slot {
        CachedSlot::Fresh(cached) => Ok((cached, false)),
        CachedSlot::Stale(stale) => match api
            .list_project_versions_conditional(
                project_id,
                &ListVersionsQuery::default(),
                Some(&stale.validators),
                cancel,
            )
            .await?
        {
            ConditionalResponse::NotModified {
                etag,
                last_modified,
            } => {
                cache_touch_revalidated(
                    remote_cache,
                    vers_key,
                    etag.as_deref(),
                    last_modified.as_deref(),
                );
                Ok((stale.value, false))
            }
            ConditionalResponse::Modified {
                value,
                etag,
                last_modified,
            } => {
                let validators = CacheValidators {
                    etag,
                    last_modified,
                };
                cache_put_json_with_validators(
                    remote_cache,
                    vers_key,
                    VERSIONS_CACHE_CATEGORY,
                    &value,
                    &validators,
                );
                Ok((value, true))
            }
        },
        CachedSlot::Miss => match api
            .list_project_versions_conditional(
                project_id,
                &ListVersionsQuery::default(),
                None,
                cancel,
            )
            .await?
        {
            ConditionalResponse::Modified {
                value,
                etag,
                last_modified,
            } => {
                let validators = CacheValidators {
                    etag,
                    last_modified,
                };
                cache_put_json_with_validators(
                    remote_cache,
                    vers_key,
                    VERSIONS_CACHE_CATEGORY,
                    &value,
                    &validators,
                );
                Ok((value, true))
            }
            ConditionalResponse::NotModified { .. } => {
                Err(silex_content::ContentError::ModrinthApi {
                    status: Some(304),
                    url: project_id.to_owned(),
                    detail: "unexpected 304 Not Modified without cached versions".to_owned(),
                })
            }
        },
    }
}

/// 并发拉取项目详情与全量版本列表（按需走条件校验并回写本地缓存）。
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
    let (detail, proj_changed) = proj_res?;
    let (versions, vers_changed) = vers_res?;

    Ok(ProjectBundleResult {
        detail,
        versions,
        any_changed: proj_changed || vers_changed,
    })
}

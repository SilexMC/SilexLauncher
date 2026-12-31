//! Modrinth v2 API 请求分发、端点拼接、短宽限期对冲竞速与镜像健康反馈逻辑。

use std::time::{Duration, Instant};

use reqwest::{Method, StatusCode};
use serde::Serialize;
use serde::de::DeserializeOwned;
use silex_core::net::ResourceKind;
use tokio_util::sync::CancellationToken;
use tracing::debug;
use url::Url;

use crate::error::{ContentError, Result};
use crate::modrinth::client::http::{JsonRequest, RetryPolicy, request_json_optional};
use crate::modrinth::client::{CacheValidators, ConditionalResponse, ModrinthClient};

/// 顺序候选分发请求参数。
pub(super) struct SequentialRequest<'a, B> {
    pub policy: &'a RetryPolicy,
    pub method: &'a Method,
    pub candidates: &'a [Url],
    pub body: Option<&'a B>,
    pub validators: Option<&'a CacheValidators>,
    pub cancel: &'a CancellationToken,
}

/// 候选请求地址集合：单源场景零堆分配、零 `Url` 克隆。
enum CandidateUrls<'a> {
    Single(&'a Url),
    Multiple(Vec<Url>),
}

impl<'a> CandidateUrls<'a> {
    fn as_slice(&self) -> &[Url] {
        match self {
            Self::Single(url) => std::slice::from_ref(*url),
            Self::Multiple(urls) => urls.as_slice(),
        }
    }
}

impl ModrinthClient {
    /// 安全拼接 API 端点路径（逐段编码，杜绝注入）。
    pub(super) fn endpoint_url(&self, segments: &[&str]) -> Result<Url> {
        let mut url =
            Url::parse(&self.config.base_url).map_err(|err| ContentError::ModrinthApi {
                status: None,
                url: self.config.base_url.clone(),
                detail: format!("invalid base url: {err}"),
            })?;
        {
            let mut path = url
                .path_segments_mut()
                .map_err(|()| ContentError::ModrinthApi {
                    status: None,
                    url: self.config.base_url.clone(),
                    detail: "base url cannot be a base".to_owned(),
                })?;
            path.pop_if_empty();
            for segment in segments {
                path.push(segment);
            }
        }
        Ok(url)
    }

    pub(super) async fn get_json<T: DeserializeOwned>(
        &self,
        url: &Url,
        cancel: &CancellationToken,
    ) -> Result<T> {
        self.request_json(&Method::GET, url, None::<&()>, cancel)
            .await
    }

    pub(super) async fn get_json_conditional<T: DeserializeOwned>(
        &self,
        url: &Url,
        validators: Option<&CacheValidators>,
        cancel: &CancellationToken,
    ) -> Result<ConditionalResponse<T>> {
        self.request_json_optional_conditional(&Method::GET, url, None::<&()>, validators, cancel)
            .await?
            .ok_or_else(|| ContentError::ModrinthApi {
                status: Some(StatusCode::NOT_FOUND.as_u16()),
                url: url.to_string(),
                detail: "resource not found".to_owned(),
            })
    }

    pub(super) async fn request_json<T: DeserializeOwned, B: Serialize>(
        &self,
        method: &Method,
        url: &Url,
        body: Option<&B>,
        cancel: &CancellationToken,
    ) -> Result<T> {
        self.request_json_optional(method, url, body, cancel)
            .await?
            .ok_or_else(|| ContentError::ModrinthApi {
                status: Some(StatusCode::NOT_FOUND.as_u16()),
                url: url.to_string(),
                detail: "resource not found".to_owned(),
            })
    }

    /// 发送 JSON 请求（不带条件验证器，404 返回 `Ok(None)`）。
    pub(super) async fn request_json_optional<T: DeserializeOwned, B: Serialize>(
        &self,
        method: &Method,
        url: &Url,
        body: Option<&B>,
        cancel: &CancellationToken,
    ) -> Result<Option<T>> {
        match self
            .request_json_optional_conditional(method, url, body, None, cancel)
            .await?
        {
            None => Ok(None),
            Some(ConditionalResponse::Modified { value, .. }) => Ok(Some(value)),
            Some(ConditionalResponse::NotModified { .. }) => Err(ContentError::ModrinthApi {
                status: Some(StatusCode::NOT_MODIFIED.as_u16()),
                url: url.to_string(),
                detail: "unexpected 304 Not Modified without conditional validators".to_owned(),
            }),
        }
    }

    /// 发送条件 JSON 请求：
    /// - 对多候选源 GET 请求且启用 `hedge_delay` 时执行短宽限期对冲竞速；
    /// - 其余场景按候选顺序尝试，并在成功/失败时向 `MirrorProvider` 上报健康状态。
    pub(super) async fn request_json_optional_conditional<T: DeserializeOwned, B: Serialize>(
        &self,
        method: &Method,
        url: &Url,
        body: Option<&B>,
        validators: Option<&CacheValidators>,
        cancel: &CancellationToken,
    ) -> Result<Option<ConditionalResponse<T>>> {
        let candidates = self.resolve_candidate_urls(method, url);
        let candidate_slice = candidates.as_slice();
        let policy = self.retry_policy();

        if *method == Method::GET
            && candidate_slice.len() >= 2
            && !self.config.hedge_delay.is_zero()
        {
            return self
                .dispatch_hedged_get(&policy, candidate_slice, body, validators, cancel)
                .await;
        }

        self.dispatch_sequential(SequentialRequest {
            policy: &policy,
            method,
            candidates: candidate_slice,
            body,
            validators,
            cancel,
        })
        .await
    }

    /// 按候选顺序依次发送请求并向镜像路由器上报成功/失败反馈。
    pub(super) async fn dispatch_sequential<T: DeserializeOwned, B: Serialize>(
        &self,
        req: SequentialRequest<'_, B>,
    ) -> Result<Option<ConditionalResponse<T>>> {
        let SequentialRequest {
            policy,
            method,
            candidates,
            body,
            validators,
            cancel,
        } = req;
        let total = candidates.len();

        for (idx, candidate) in candidates.iter().enumerate() {
            let has_next = idx + 1 < total;
            let started = Instant::now();
            match request_json_optional(
                &self.client,
                policy,
                JsonRequest {
                    method,
                    url: candidate,
                    body,
                    validators,
                    cancel,
                    fast_fallback: has_next,
                },
            )
            .await
            {
                Ok(Some(value)) => {
                    self.report_mirror_success(candidate, started.elapsed());
                    return Ok(Some(value));
                }
                Ok(None) if has_next => {
                    debug!(
                        url = %candidate,
                        "Modrinth API 镜像返回 404，回退至下一个候选地址"
                    );
                }
                Ok(None) => return Ok(None),
                Err(err) if err.is_cancelled() => return Err(err),
                Err(err) => {
                    self.report_mirror_failure(candidate, is_rate_limited_error(&err));
                    if has_next && should_fallback_on_error(&err) {
                        debug!(
                            url = %candidate,
                            error = %err,
                            "Modrinth API 候选地址请求失败，回退至下一个候选地址"
                        );
                    } else {
                        return Err(err);
                    }
                }
            }
        }

        Ok(None)
    }

    /// 为 GET 请求解析镜像候选 URL 列表（未配置镜像或非 GET 请求直接借用原 URL，零分配）。
    fn resolve_candidate_urls<'a>(&self, method: &Method, url: &'a Url) -> CandidateUrls<'a> {
        if *method != Method::GET {
            return CandidateUrls::Single(url);
        }
        let Some(mirror) = &self.mirror_provider else {
            return CandidateUrls::Single(url);
        };
        let Ok(raw_candidates) =
            mirror.resolve_candidates(ResourceKind::CommunityApi, url.as_str())
        else {
            return CandidateUrls::Single(url);
        };
        let parsed: Vec<Url> = raw_candidates
            .into_iter()
            .filter_map(|candidate| Url::parse(&candidate).ok())
            .collect();
        if parsed.is_empty() {
            CandidateUrls::Single(url)
        } else {
            CandidateUrls::Multiple(parsed)
        }
    }

    pub(super) fn report_mirror_success(&self, url: &Url, latency: Duration) {
        if let Some(mirror) = &self.mirror_provider {
            mirror.report_success(url.as_str(), latency);
        }
    }

    pub(super) fn report_mirror_failure(&self, url: &Url, is_rate_limited: bool) {
        if let Some(mirror) = &self.mirror_provider {
            mirror.report_failure(url.as_str(), is_rate_limited);
        }
    }
}

/// 判断请求失败是否允许从当前镜像候选地址回退到下一个候选地址。
pub(super) fn should_fallback_on_error(err: &ContentError) -> bool {
    match err {
        ContentError::ModrinthApi { status: None, .. } => true,
        ContentError::ModrinthApi {
            status: Some(code), ..
        } => *code >= 500 || *code == 408 || *code == 429,
        _ => false,
    }
}

/// 判断请求错误是否属于 HTTP 429 限流。
pub(super) fn is_rate_limited_error(err: &ContentError) -> bool {
    matches!(
        err,
        ContentError::ModrinthApi {
            status: Some(429),
            ..
        }
    )
}

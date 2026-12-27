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
use crate::modrinth::client::http::{RetryPolicy, request_json_optional};
use crate::modrinth::client::{CacheValidators, ConditionalResponse, ModrinthClient};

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
        url: Url,
        cancel: CancellationToken,
    ) -> Result<T> {
        self.request_json(Method::GET, url, None::<&()>, cancel)
            .await
    }

    pub(super) async fn get_json_conditional<T: DeserializeOwned>(
        &self,
        url: Url,
        validators: Option<&CacheValidators>,
        cancel: CancellationToken,
    ) -> Result<ConditionalResponse<T>> {
        self.request_json_optional_conditional(
            Method::GET,
            url.clone(),
            None::<&()>,
            validators,
            cancel,
        )
        .await?
        .ok_or_else(|| ContentError::ModrinthApi {
            status: Some(StatusCode::NOT_FOUND.as_u16()),
            url: url.to_string(),
            detail: "resource not found".to_owned(),
        })
    }

    pub(super) async fn request_json<T: DeserializeOwned, B: Serialize>(
        &self,
        method: Method,
        url: Url,
        body: Option<&B>,
        cancel: CancellationToken,
    ) -> Result<T> {
        self.request_json_optional(method, url.clone(), body, cancel)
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
        method: Method,
        url: Url,
        body: Option<&B>,
        cancel: CancellationToken,
    ) -> Result<Option<T>> {
        match self
            .request_json_optional_conditional(method, url.clone(), body, None, cancel)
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
        method: Method,
        url: Url,
        body: Option<&B>,
        validators: Option<&CacheValidators>,
        cancel: CancellationToken,
    ) -> Result<Option<ConditionalResponse<T>>> {
        let candidates = self.resolve_candidate_urls(&method, &url);
        let policy = self.retry_policy();

        if method == Method::GET && candidates.len() >= 2 && !self.config.hedge_delay.is_zero() {
            return self
                .dispatch_hedged_get(&policy, &candidates, body, validators, cancel)
                .await;
        }

        self.dispatch_sequential(&policy, method, &candidates, body, validators, cancel)
            .await
    }

    /// 按候选顺序依次发送请求并向镜像路由器上报成功/失败反馈。
    async fn dispatch_sequential<T: DeserializeOwned, B: Serialize>(
        &self,
        policy: &RetryPolicy,
        method: Method,
        candidates: &[Url],
        body: Option<&B>,
        validators: Option<&CacheValidators>,
        cancel: CancellationToken,
    ) -> Result<Option<ConditionalResponse<T>>> {
        let total = candidates.len();

        for (idx, candidate) in candidates.iter().enumerate() {
            let has_next = idx + 1 < total;
            let started = Instant::now();
            match request_json_optional(
                &self.client,
                policy,
                method.clone(),
                candidate.clone(),
                body,
                validators,
                cancel.clone(),
                has_next,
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

    /// 对多候选源 GET 请求执行短宽限期对冲竞速（Hedged Request）。
    async fn dispatch_hedged_get<T: DeserializeOwned, B: Serialize>(
        &self,
        policy: &RetryPolicy,
        candidates: &[Url],
        body: Option<&B>,
        validators: Option<&CacheValidators>,
        cancel: CancellationToken,
    ) -> Result<Option<ConditionalResponse<T>>> {
        let [c0, c1, rest @ ..] = candidates else {
            return self
                .dispatch_sequential(policy, Method::GET, candidates, body, validators, cancel)
                .await;
        };

        if cancel.is_cancelled() {
            return Err(ContentError::Core(silex_core::CoreError::Cancelled));
        }

        let cancel0 = cancel.child_token();
        let started0 = Instant::now();
        let fut0 = request_json_optional(
            &self.client,
            policy,
            Method::GET,
            c0.clone(),
            body,
            validators,
            cancel0.clone(),
            true,
        );
        tokio::pin!(fut0);

        enum Phase1<T> {
            Cancelled,
            FirstDone(Result<Option<ConditionalResponse<T>>>),
            HedgeElapsed,
        }

        let phase1 = tokio::select! {
            biased;
            () = cancel.cancelled() => Phase1::Cancelled,
            res0 = &mut fut0 => Phase1::FirstDone(res0),
            () = tokio::time::sleep(self.config.hedge_delay) => Phase1::HedgeElapsed,
        };

        match phase1 {
            Phase1::Cancelled => {
                cancel0.cancel();
                return Err(ContentError::Core(silex_core::CoreError::Cancelled));
            }
            Phase1::FirstDone(res0) => match res0 {
                Ok(Some(value)) => {
                    self.report_mirror_success(c0, started0.elapsed());
                    return Ok(Some(value));
                }
                Ok(None) => {
                    debug!(
                        url = %c0,
                        "Modrinth API 主候选在宽限期内返回 404，立即回退至后续候选"
                    );
                    return self
                        .dispatch_sequential(
                            policy,
                            Method::GET,
                            &candidates[1..],
                            body,
                            validators,
                            cancel,
                        )
                        .await;
                }
                Err(err) if err.is_cancelled() => return Err(err),
                Err(err) => {
                    self.report_mirror_failure(c0, is_rate_limited_error(&err));
                    if should_fallback_on_error(&err) {
                        debug!(
                            url = %c0,
                            error = %err,
                            "Modrinth API 主候选在宽限期内失败，立即回退至后续候选"
                        );
                        return self
                            .dispatch_sequential(
                                policy,
                                Method::GET,
                                &candidates[1..],
                                body,
                                validators,
                                cancel,
                            )
                            .await;
                    }
                    return Err(err);
                }
            },
            Phase1::HedgeElapsed => {}
        }

        debug!(
            primary = %c0,
            hedge = %c1,
            delay_ms = self.config.hedge_delay.as_millis() as u64,
            "Modrinth API 主候选超过对冲宽限期，并发启动次候选竞速"
        );

        let has_rest = !rest.is_empty();
        let cancel1 = cancel.child_token();
        let started1 = Instant::now();
        let fut1 = request_json_optional(
            &self.client,
            policy,
            Method::GET,
            c1.clone(),
            body,
            validators,
            cancel1.clone(),
            has_rest,
        );
        tokio::pin!(fut1);

        enum RaceFirst<T> {
            Cancelled,
            Zero(Result<Option<ConditionalResponse<T>>>),
            One(Result<Option<ConditionalResponse<T>>>),
        }

        let first = tokio::select! {
            biased;
            () = cancel.cancelled() => RaceFirst::Cancelled,
            res0 = &mut fut0 => RaceFirst::Zero(res0),
            res1 = &mut fut1 => RaceFirst::One(res1),
        };

        match first {
            RaceFirst::Cancelled => {
                cancel0.cancel();
                cancel1.cancel();
                Err(ContentError::Core(silex_core::CoreError::Cancelled))
            }
            RaceFirst::Zero(res0) => {
                let first_err = match res0 {
                    Ok(Some(value)) => {
                        cancel1.cancel();
                        self.report_mirror_success(c0, started0.elapsed());
                        return Ok(Some(value));
                    }
                    Err(err) if err.is_cancelled() => {
                        cancel1.cancel();
                        return Err(err);
                    }
                    Ok(None) => None,
                    Err(err) => {
                        self.report_mirror_failure(c0, is_rate_limited_error(&err));
                        Some(err)
                    }
                };

                let res1 = tokio::select! {
                    biased;
                    () = cancel.cancelled() => {
                        cancel1.cancel();
                        return Err(ContentError::Core(silex_core::CoreError::Cancelled));
                    }
                    res1 = &mut fut1 => res1,
                };
                self.finish_hedged_second(
                    res1, c1, started1, first_err, rest, policy, body, validators, cancel,
                )
                .await
            }
            RaceFirst::One(res1) => {
                let first_err = match res1 {
                    Ok(Some(value)) => {
                        cancel0.cancel();
                        self.report_mirror_success(c1, started1.elapsed());
                        return Ok(Some(value));
                    }
                    Err(err) if err.is_cancelled() => {
                        cancel0.cancel();
                        return Err(err);
                    }
                    Ok(None) => None,
                    Err(err) => {
                        self.report_mirror_failure(c1, is_rate_limited_error(&err));
                        Some(err)
                    }
                };

                let res0 = tokio::select! {
                    biased;
                    () = cancel.cancelled() => {
                        cancel0.cancel();
                        return Err(ContentError::Core(silex_core::CoreError::Cancelled));
                    }
                    res0 = &mut fut0 => res0,
                };
                self.finish_hedged_second(
                    res0, c0, started0, first_err, rest, policy, body, validators, cancel,
                )
                .await
            }
        }
    }

    /// 处理对冲竞速中第二个完成的候选结果，必要时继续顺序尝试剩余候选。
    #[allow(clippy::too_many_arguments)]
    async fn finish_hedged_second<T: DeserializeOwned, B: Serialize>(
        &self,
        second_res: Result<Option<ConditionalResponse<T>>>,
        second_url: &Url,
        second_started: Instant,
        first_err: Option<ContentError>,
        rest: &[Url],
        policy: &RetryPolicy,
        body: Option<&B>,
        validators: Option<&CacheValidators>,
        cancel: CancellationToken,
    ) -> Result<Option<ConditionalResponse<T>>> {
        match second_res {
            Ok(Some(value)) => {
                self.report_mirror_success(second_url, second_started.elapsed());
                Ok(Some(value))
            }
            Err(err) if err.is_cancelled() => Err(err),
            Ok(None) => {
                if !rest.is_empty() {
                    return self
                        .dispatch_sequential(policy, Method::GET, rest, body, validators, cancel)
                        .await;
                }
                if let Some(err) = first_err {
                    Err(err)
                } else {
                    Ok(None)
                }
            }
            Err(err) => {
                self.report_mirror_failure(second_url, is_rate_limited_error(&err));
                if !rest.is_empty() && should_fallback_on_error(&err) {
                    return self
                        .dispatch_sequential(policy, Method::GET, rest, body, validators, cancel)
                        .await;
                }
                Err(err)
            }
        }
    }

    /// 为 GET 请求解析镜像候选 URL 列表（未配置镜像或非 GET 请求直接返回原 URL）。
    fn resolve_candidate_urls(&self, method: &Method, url: &Url) -> Vec<Url> {
        if *method != Method::GET {
            return vec![url.clone()];
        }
        let Some(mirror) = &self.mirror_provider else {
            return vec![url.clone()];
        };
        let Ok(raw_candidates) =
            mirror.resolve_candidates(ResourceKind::CommunityApi, url.as_str())
        else {
            return vec![url.clone()];
        };
        let parsed: Vec<Url> = raw_candidates
            .into_iter()
            .filter_map(|candidate| Url::parse(&candidate).ok())
            .collect();
        if parsed.is_empty() {
            vec![url.clone()]
        } else {
            parsed
        }
    }

    fn report_mirror_success(&self, url: &Url, latency: Duration) {
        if let Some(mirror) = &self.mirror_provider {
            mirror.report_success(url.as_str(), latency);
        }
    }

    fn report_mirror_failure(&self, url: &Url, is_rate_limited: bool) {
        if let Some(mirror) = &self.mirror_provider {
            mirror.report_failure(url.as_str(), is_rate_limited);
        }
    }
}

/// 判断请求失败是否允许从当前镜像候选地址回退到下一个候选地址。
fn should_fallback_on_error(err: &ContentError) -> bool {
    match err {
        ContentError::ModrinthApi { status: None, .. } => true,
        ContentError::ModrinthApi {
            status: Some(code), ..
        } => *code >= 500 || *code == 408 || *code == 429,
        _ => false,
    }
}

/// 判断请求错误是否属于 HTTP 429 限流。
fn is_rate_limited_error(err: &ContentError) -> bool {
    matches!(
        err,
        ContentError::ModrinthApi {
            status: Some(429),
            ..
        }
    )
}

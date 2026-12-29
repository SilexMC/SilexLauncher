//! Modrinth v2 API 多候选源 GET 短宽限期对冲竞速引擎（Hedged Request）。

use std::time::Instant;

use reqwest::Method;
use serde::Serialize;
use serde::de::DeserializeOwned;
use tokio_util::sync::CancellationToken;
use tracing::debug;
use url::Url;

use crate::error::{ContentError, Result};
use crate::modrinth::client::dispatch::{is_rate_limited_error, should_fallback_on_error};
use crate::modrinth::client::http::{RetryPolicy, request_json_optional};
use crate::modrinth::client::{CacheValidators, ConditionalResponse, ModrinthClient};

impl ModrinthClient {
    /// 对多候选源 GET 请求执行短宽限期对冲竞速（Hedged Request）。
    pub(super) async fn dispatch_hedged_get<T: DeserializeOwned, B: Serialize>(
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
}

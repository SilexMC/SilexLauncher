//! Modrinth v2 API 多候选源 GET 短宽限期对冲竞速引擎（Hedged Request）。

use std::future::Future;
use std::pin::Pin;
use std::time::Instant;

use reqwest::Method;
use serde::Serialize;
use serde::de::DeserializeOwned;
use tokio_util::sync::CancellationToken;
use tracing::debug;
use url::Url;

use crate::error::{ContentError, Result};
use crate::modrinth::client::dispatch::{
    SequentialRequest, is_rate_limited_error, should_fallback_on_error,
};
use crate::modrinth::client::http::{JsonRequest, RetryPolicy, request_json_optional};
use crate::modrinth::client::{CacheValidators, ConditionalResponse, ModrinthClient};

/// 对冲竞速共享请求上下文。
struct HedgedContext<'a, B> {
    policy: &'a RetryPolicy,
    body: Option<&'a B>,
    validators: Option<&'a CacheValidators>,
    cancel: &'a CancellationToken,
}

/// 对冲竞速中单个候选请求的元信息。
struct HedgedTarget<'a> {
    url: &'a Url,
    started: Instant,
    cancel: CancellationToken,
}

impl ModrinthClient {
    /// 对多候选源 GET 请求执行短宽限期对冲竞速（Hedged Request）。
    pub(super) async fn dispatch_hedged_get<T: DeserializeOwned, B: Serialize>(
        &self,
        policy: &RetryPolicy,
        candidates: &[Url],
        body: Option<&B>,
        validators: Option<&CacheValidators>,
        cancel: &CancellationToken,
    ) -> Result<Option<ConditionalResponse<T>>> {
        let [c0, c1, rest @ ..] = candidates else {
            return self
                .dispatch_sequential(SequentialRequest {
                    policy,
                    method: &Method::GET,
                    candidates,
                    body,
                    validators,
                    cancel,
                })
                .await;
        };

        if cancel.is_cancelled() {
            return Err(ContentError::Core(silex_core::CoreError::Cancelled));
        }

        let ctx = HedgedContext {
            policy,
            body,
            validators,
            cancel,
        };
        let primary = HedgedTarget {
            url: c0,
            started: Instant::now(),
            cancel: cancel.child_token(),
        };
        let fut0 = request_json_optional(
            &self.client,
            policy,
            JsonRequest {
                method: &Method::GET,
                url: c0,
                body,
                validators,
                cancel: &primary.cancel,
                fast_fallback: true,
            },
        );
        tokio::pin!(fut0);

        enum GraceOutcome<T> {
            Cancelled,
            PrimaryDone(Result<Option<ConditionalResponse<T>>>),
            Elapsed,
        }

        let grace = tokio::select! {
            biased;
            () = cancel.cancelled() => GraceOutcome::Cancelled,
            res0 = &mut fut0 => GraceOutcome::PrimaryDone(res0),
            () = tokio::time::sleep(self.config.hedge_delay) => GraceOutcome::Elapsed,
        };

        match grace {
            GraceOutcome::Cancelled => {
                primary.cancel.cancel();
                Err(ContentError::Core(silex_core::CoreError::Cancelled))
            }
            GraceOutcome::PrimaryDone(res0) => {
                self.handle_grace_primary_done(res0, &primary, &candidates[1..], &ctx)
                    .await
            }
            GraceOutcome::Elapsed => {
                self.race_primary_and_hedge(fut0, &primary, c1, rest, &ctx)
                    .await
            }
        }
    }

    /// 处理主候选在宽限期内完成的结果，必要时立即回退至后续候选。
    async fn handle_grace_primary_done<T: DeserializeOwned, B: Serialize>(
        &self,
        res0: Result<Option<ConditionalResponse<T>>>,
        primary: &HedgedTarget<'_>,
        remaining: &[Url],
        ctx: &HedgedContext<'_, B>,
    ) -> Result<Option<ConditionalResponse<T>>> {
        match res0 {
            Ok(Some(value)) => {
                self.report_mirror_success(primary.url, primary.started.elapsed());
                Ok(Some(value))
            }
            Ok(None) => {
                debug!(
                    url = %primary.url,
                    "Modrinth API 主候选在宽限期内返回 404，立即回退至后续候选"
                );
                self.dispatch_sequential(SequentialRequest {
                    policy: ctx.policy,
                    method: &Method::GET,
                    candidates: remaining,
                    body: ctx.body,
                    validators: ctx.validators,
                    cancel: ctx.cancel,
                })
                .await
            }
            Err(err) if err.is_cancelled() => Err(err),
            Err(err) => {
                self.report_mirror_failure(primary.url, is_rate_limited_error(&err));
                if should_fallback_on_error(&err) {
                    debug!(
                        url = %primary.url,
                        error = %err,
                        "Modrinth API 主候选在宽限期内失败，立即回退至后续候选"
                    );
                    return self
                        .dispatch_sequential(SequentialRequest {
                            policy: ctx.policy,
                            method: &Method::GET,
                            candidates: remaining,
                            body: ctx.body,
                            validators: ctx.validators,
                            cancel: ctx.cancel,
                        })
                        .await;
                }
                Err(err)
            }
        }
    }

    /// 主候选超出宽限期后，并发启动次候选并与主候选竞速。
    async fn race_primary_and_hedge<T, B, F0>(
        &self,
        mut fut0: Pin<&mut F0>,
        primary: &HedgedTarget<'_>,
        hedge_url: &Url,
        rest: &[Url],
        ctx: &HedgedContext<'_, B>,
    ) -> Result<Option<ConditionalResponse<T>>>
    where
        T: DeserializeOwned,
        B: Serialize,
        F0: Future<Output = Result<Option<ConditionalResponse<T>>>>,
    {
        debug!(
            primary = %primary.url,
            hedge = %hedge_url,
            delay_ms = self.config.hedge_delay.as_millis() as u64,
            "Modrinth API 主候选超过对冲宽限期，并发启动次候选竞速"
        );

        let hedge = HedgedTarget {
            url: hedge_url,
            started: Instant::now(),
            cancel: ctx.cancel.child_token(),
        };
        let fut1 = request_json_optional(
            &self.client,
            ctx.policy,
            JsonRequest {
                method: &Method::GET,
                url: hedge_url,
                body: ctx.body,
                validators: ctx.validators,
                cancel: &hedge.cancel,
                fast_fallback: !rest.is_empty(),
            },
        );
        tokio::pin!(fut1);

        enum RaceFirst<T> {
            Cancelled,
            Zero(Result<Option<ConditionalResponse<T>>>),
            One(Result<Option<ConditionalResponse<T>>>),
        }

        let first = tokio::select! {
            biased;
            () = ctx.cancel.cancelled() => RaceFirst::Cancelled,
            res0 = &mut fut0 => RaceFirst::Zero(res0),
            res1 = &mut fut1 => RaceFirst::One(res1),
        };

        match first {
            RaceFirst::Cancelled => {
                primary.cancel.cancel();
                hedge.cancel.cancel();
                Err(ContentError::Core(silex_core::CoreError::Cancelled))
            }
            RaceFirst::Zero(res0) => {
                self.resolve_after_first_finished((res0, primary), fut1, &hedge, rest, ctx)
                    .await
            }
            RaceFirst::One(res1) => {
                self.resolve_after_first_finished((res1, &hedge), fut0, primary, rest, ctx)
                    .await
            }
        }
    }

    /// 评估竞速先完成方结果；若未命中有效响应则继续等待另一方并回退剩余候选。
    async fn resolve_after_first_finished<T, B, FSecond>(
        &self,
        (first_res, first_target): (Result<Option<ConditionalResponse<T>>>, &HedgedTarget<'_>),
        mut second_fut: Pin<&mut FSecond>,
        second_target: &HedgedTarget<'_>,
        rest: &[Url],
        ctx: &HedgedContext<'_, B>,
    ) -> Result<Option<ConditionalResponse<T>>>
    where
        T: DeserializeOwned,
        B: Serialize,
        FSecond: Future<Output = Result<Option<ConditionalResponse<T>>>>,
    {
        let first_err = match first_res {
            Ok(Some(value)) => {
                second_target.cancel.cancel();
                self.report_mirror_success(first_target.url, first_target.started.elapsed());
                return Ok(Some(value));
            }
            Err(err) if err.is_cancelled() => {
                second_target.cancel.cancel();
                return Err(err);
            }
            Ok(None) => None,
            Err(err) => {
                self.report_mirror_failure(first_target.url, is_rate_limited_error(&err));
                Some(err)
            }
        };

        let second_res = tokio::select! {
            biased;
            () = ctx.cancel.cancelled() => {
                second_target.cancel.cancel();
                return Err(ContentError::Core(silex_core::CoreError::Cancelled));
            }
            res = &mut second_fut => res,
        };
        self.finish_hedged_second(second_res, second_target, first_err, rest, ctx)
            .await
    }

    /// 处理对冲竞速中第二个完成的候选结果，必要时继续顺序尝试剩余候选。
    async fn finish_hedged_second<T: DeserializeOwned, B: Serialize>(
        &self,
        second_res: Result<Option<ConditionalResponse<T>>>,
        second_target: &HedgedTarget<'_>,
        first_err: Option<ContentError>,
        rest: &[Url],
        ctx: &HedgedContext<'_, B>,
    ) -> Result<Option<ConditionalResponse<T>>> {
        match second_res {
            Ok(Some(value)) => {
                self.report_mirror_success(second_target.url, second_target.started.elapsed());
                Ok(Some(value))
            }
            Err(err) if err.is_cancelled() => Err(err),
            Ok(None) => {
                if !rest.is_empty() {
                    return self
                        .dispatch_sequential(SequentialRequest {
                            policy: ctx.policy,
                            method: &Method::GET,
                            candidates: rest,
                            body: ctx.body,
                            validators: ctx.validators,
                            cancel: ctx.cancel,
                        })
                        .await;
                }
                if let Some(err) = first_err {
                    Err(err)
                } else {
                    Ok(None)
                }
            }
            Err(err) => {
                self.report_mirror_failure(second_target.url, is_rate_limited_error(&err));
                if !rest.is_empty() && should_fallback_on_error(&err) {
                    return self
                        .dispatch_sequential(SequentialRequest {
                            policy: ctx.policy,
                            method: &Method::GET,
                            candidates: rest,
                            body: ctx.body,
                            validators: ctx.validators,
                            cancel: ctx.cancel,
                        })
                        .await;
                }
                Err(err)
            }
        }
    }
}

//! 经镜像源自动回退、多轮指数退避重试、带大小上限与取消保护的远程文本抓取辅助。

use std::time::{Duration, Instant};

use reqwest::StatusCode;
use tokio_util::sync::CancellationToken;

use crate::error::{CoreError, Result};
use crate::net::mirror::{MirrorProvider, ResourceKind};

/// 远程文本元数据抓取默认大小上限（16 MiB），防止异常超大响应体耗尽内存。
pub const DEFAULT_MAX_TEXT_RESPONSE_BYTES: u64 = 16 * 1024 * 1024;

/// 远程文本抓取默认额外重试轮数（总尝试轮数 = 1 + `DEFAULT_FETCH_MAX_RETRIES`，默认共 3 轮）。
const DEFAULT_FETCH_MAX_RETRIES: usize = 2;

/// 远程文本抓取默认指数退避初始等待时长。
const DEFAULT_FETCH_INITIAL_BACKOFF: Duration = Duration::from_millis(200);

/// 远程文本抓取默认指数退避最大等待时长。
const DEFAULT_FETCH_MAX_BACKOFF: Duration = Duration::from_secs(3);

/// 远程文本抓取的大小上限与多轮指数退避重试参数。
#[derive(Debug, Clone, Copy)]
struct FetchRetryOptions {
    max_bytes: u64,
    max_retries: usize,
    initial_backoff: Duration,
    max_backoff: Duration,
}

/// 经 [`MirrorProvider`] 按默认上限（16 MiB）抓取远程 UTF-8 文本资源。
///
/// 按候选优先级依次请求并在失败时自动回退与指数退避重试；全程响应 `cancel` 取消信号。
pub async fn fetch_text_with_mirror(
    client: &reqwest::Client,
    mirror: &dyn MirrorProvider,
    kind: ResourceKind,
    official_url: &str,
    cancel: &CancellationToken,
) -> Result<String> {
    fetch_text_with_mirror_limited(
        client,
        mirror,
        kind,
        official_url,
        DEFAULT_MAX_TEXT_RESPONSE_BYTES,
        cancel,
    )
    .await
}

/// 经 [`MirrorProvider`] 按指定字节上限抓取远程 UTF-8 文本资源。
///
/// 同时校验响应头 `Content-Length` 与流式分块累计字节数，避免超大响应体耗尽内存。
/// 每轮动态重新解析候选源列表以使健康状态更新生效，全源失败后按指数退避重试（默认最多 3 轮）；
/// 全程响应 `cancel` 取消信号，所有轮次均失败时返回 [`CoreError::Mirror`]。
pub async fn fetch_text_with_mirror_limited(
    client: &reqwest::Client,
    mirror: &dyn MirrorProvider,
    kind: ResourceKind,
    official_url: &str,
    max_bytes: u64,
    cancel: &CancellationToken,
) -> Result<String> {
    fetch_text_with_options(
        client,
        mirror,
        kind,
        official_url,
        FetchRetryOptions {
            max_bytes,
            max_retries: DEFAULT_FETCH_MAX_RETRIES,
            initial_backoff: DEFAULT_FETCH_INITIAL_BACKOFF,
            max_backoff: DEFAULT_FETCH_MAX_BACKOFF,
        },
        cancel,
    )
    .await
}

/// 内部多轮抓取上下文，避免长参数列表。
struct FetchRequest<'a> {
    client: &'a reqwest::Client,
    mirror: &'a dyn MirrorProvider,
    kind: ResourceKind,
    official_url: &'a str,
    options: FetchRetryOptions,
    cancel: &'a CancellationToken,
}

/// 经 [`MirrorProvider`] 按候选源依次抓取远程文本并执行解析，支持健康上报、多源回退与瞬态故障退避重试。
pub(crate) async fn fetch_parsed_text_with_mirror<T, F>(
    client: &reqwest::Client,
    mirror: &dyn MirrorProvider,
    kind: ResourceKind,
    official_url: &str,
    cancel: &CancellationToken,
    parse: F,
) -> Result<T>
where
    F: Fn(&str) -> Result<T>,
{
    fetch_with_options(
        FetchRequest {
            client,
            mirror,
            kind,
            official_url,
            options: FetchRetryOptions {
                max_bytes: DEFAULT_MAX_TEXT_RESPONSE_BYTES,
                max_retries: DEFAULT_FETCH_MAX_RETRIES,
                initial_backoff: DEFAULT_FETCH_INITIAL_BACKOFF,
                max_backoff: DEFAULT_FETCH_MAX_BACKOFF,
            },
            cancel,
        },
        parse,
    )
    .await
}

/// 按指定大小上限与重试策略执行多轮镜像回退抓取。
async fn fetch_text_with_options(
    client: &reqwest::Client,
    mirror: &dyn MirrorProvider,
    kind: ResourceKind,
    official_url: &str,
    options: FetchRetryOptions,
    cancel: &CancellationToken,
) -> Result<String> {
    fetch_with_options(
        FetchRequest {
            client,
            mirror,
            kind,
            official_url,
            options,
            cancel,
        },
        |body| Ok(body.to_owned()),
    )
    .await
}

/// 按指定大小上限、重试策略与解析器执行多轮镜像回退抓取。
async fn fetch_with_options<T, F>(req: FetchRequest<'_>, parse: F) -> Result<T>
where
    F: Fn(&str) -> Result<T>,
{
    let FetchRequest {
        client,
        mirror,
        kind,
        official_url,
        options,
        cancel,
    } = req;
    if cancel.is_cancelled() {
        return Err(CoreError::Cancelled);
    }

    let mut last_url = official_url.to_owned();
    let mut last_detail = String::new();

    for round in 0..=options.max_retries {
        if cancel.is_cancelled() {
            return Err(CoreError::Cancelled);
        }

        let candidates = mirror.resolve_candidates(kind, official_url)?;
        if candidates.is_empty() {
            return Err(CoreError::Mirror {
                url: official_url.to_owned(),
                detail: "mirror provider returned no candidate urls".to_owned(),
            });
        }

        let mut any_retryable = false;

        for candidate in candidates {
            if cancel.is_cancelled() {
                return Err(CoreError::Cancelled);
            }
            let started = Instant::now();

            match fetch_single_text(client, &candidate, options.max_bytes, cancel).await {
                Ok(body) => match parse(&body) {
                    Ok(value) => {
                        mirror.report_success(&candidate, started.elapsed());
                        return Ok(value);
                    }
                    Err(err) => {
                        mirror.report_failure(&candidate, false);
                        last_url = candidate;
                        last_detail = err.to_string();
                    }
                },
                Err(SingleFetchError::Cancelled) => return Err(CoreError::Cancelled),
                Err(SingleFetchError::NotFound { detail }) => {
                    // HTTP 404 仅表示该资源在当前候选源未同步，回退至下一候选源但不触发整站失败上报
                    last_url = candidate;
                    last_detail = detail;
                }
                Err(SingleFetchError::NonRetryable { detail }) => {
                    mirror.report_failure(&candidate, false);
                    last_url = candidate;
                    last_detail = detail;
                }
                Err(SingleFetchError::Retryable {
                    detail,
                    is_rate_limited,
                }) => {
                    any_retryable = true;
                    mirror.report_failure(&candidate, is_rate_limited);
                    last_url = candidate;
                    last_detail = detail;
                }
            }
        }

        if !any_retryable || round == options.max_retries {
            break;
        }

        let delay = fetch_backoff_duration(options.initial_backoff, options.max_backoff, round);
        tokio::select! {
            biased;
            () = cancel.cancelled() => return Err(CoreError::Cancelled),
            () = tokio::time::sleep(delay) => {}
        }
    }

    Err(CoreError::Mirror {
        url: last_url,
        detail: last_detail,
    })
}

/// 计算指定轮次的指数退避等待时长。
fn fetch_backoff_duration(initial: Duration, max: Duration, round: usize) -> Duration {
    let shift = u32::try_from(round).unwrap_or(u32::MAX).min(16);
    let factor = 1u32.checked_shl(shift).unwrap_or(u32::MAX);
    initial.saturating_mul(factor).min(max)
}

/// 单候选源抓取错误分类。
enum SingleFetchError {
    Cancelled,
    NotFound {
        detail: String,
    },
    NonRetryable {
        detail: String,
    },
    Retryable {
        detail: String,
        is_rate_limited: bool,
    },
}

impl SingleFetchError {
    fn retryable(detail: String) -> Self {
        Self::Retryable {
            detail,
            is_rate_limited: false,
        }
    }
}

/// 向单个候选 URL 发起 GET 请求并在大小上限内读取完整 UTF-8 文本。
async fn fetch_single_text(
    client: &reqwest::Client,
    url: &str,
    max_bytes: u64,
    cancel: &CancellationToken,
) -> std::result::Result<String, SingleFetchError> {
    let mut resp = tokio::select! {
        biased;
        () = cancel.cancelled() => return Err(SingleFetchError::Cancelled),
        res = client.get(url).send() => match res {
            Ok(resp) => resp,
            Err(err) => {
                return Err(SingleFetchError::retryable(format!(
                    "request error: {err}"
                )));
            }
        }
    };

    let status = resp.status();
    if status == StatusCode::NOT_FOUND {
        return Err(SingleFetchError::NotFound {
            detail: format!("unexpected http status {status}"),
        });
    }
    if !status.is_success() {
        return Err(SingleFetchError::Retryable {
            detail: format!("unexpected http status {status}"),
            is_rate_limited: status == StatusCode::TOO_MANY_REQUESTS,
        });
    }

    if let Some(len) = resp.content_length()
        && len > max_bytes
    {
        return Err(SingleFetchError::NonRetryable {
            detail: format!("response body exceeds limit ({len} bytes > {max_bytes} bytes)"),
        });
    }

    let mut raw_bytes = Vec::new();
    loop {
        let chunk = tokio::select! {
            biased;
            () = cancel.cancelled() => return Err(SingleFetchError::Cancelled),
            res = resp.chunk() => match res {
                Ok(chunk) => chunk,
                Err(err) => {
                    return Err(SingleFetchError::retryable(format!(
                        "failed to read response body: {err}"
                    )));
                }
            }
        };

        let Some(bytes) = chunk else {
            break;
        };
        if (raw_bytes.len() as u64).saturating_add(bytes.len() as u64) > max_bytes {
            return Err(SingleFetchError::NonRetryable {
                detail: format!("response body exceeded max size limit ({max_bytes} bytes)"),
            });
        }
        raw_bytes.extend_from_slice(&bytes);
    }

    String::from_utf8(raw_bytes).map_err(|err| SingleFetchError::NonRetryable {
        detail: format!("response body is not valid utf-8: {err}"),
    })
}

#[cfg(test)]
#[path = "../../tests/unit/net/fetch.rs"]
mod tests;

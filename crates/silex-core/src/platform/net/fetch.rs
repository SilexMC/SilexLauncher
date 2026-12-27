//! 经镜像源自动回退、带大小上限与取消保护的远程文本抓取辅助。

use std::time::Instant;

use reqwest::StatusCode;
use tokio_util::sync::CancellationToken;

use crate::error::{CoreError, Result};
use crate::platform::net::mirror::{MirrorProvider, ResourceKind};

/// 远程文本元数据抓取默认大小上限（16 MiB），防止异常超大响应体耗尽内存。
pub const DEFAULT_MAX_TEXT_RESPONSE_BYTES: u64 = 16 * 1024 * 1024;

/// 经 [`MirrorProvider`] 按默认上限（16 MiB）抓取远程 UTF-8 文本资源。
///
/// 按候选优先级依次请求并在失败时自动回退；全程响应 `cancel` 取消信号。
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
/// 全程响应 `cancel` 取消信号；所有候选源均失败时返回 [`CoreError::Mirror`]。
pub async fn fetch_text_with_mirror_limited(
    client: &reqwest::Client,
    mirror: &dyn MirrorProvider,
    kind: ResourceKind,
    official_url: &str,
    max_bytes: u64,
    cancel: &CancellationToken,
) -> Result<String> {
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

    let mut last_url = official_url.to_owned();
    let mut last_detail = String::new();

    for candidate in candidates {
        if cancel.is_cancelled() {
            return Err(CoreError::Cancelled);
        }
        last_url = candidate.clone();
        let started = Instant::now();

        match fetch_single_text(client, &candidate, max_bytes, cancel).await {
            Ok(body) => {
                mirror.report_success(&candidate, started.elapsed());
                return Ok(body);
            }
            Err(SingleFetchError::Cancelled) => return Err(CoreError::Cancelled),
            Err(SingleFetchError::Retryable {
                detail,
                is_rate_limited,
            }) => {
                mirror.report_failure(&candidate, is_rate_limited);
                last_detail = detail;
            }
        }
    }

    Err(CoreError::Mirror {
        url: last_url,
        detail: last_detail,
    })
}

/// 单候选源抓取错误分类。
enum SingleFetchError {
    Cancelled,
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
    if !status.is_success() {
        return Err(SingleFetchError::Retryable {
            detail: format!("unexpected http status {status}"),
            is_rate_limited: status == StatusCode::TOO_MANY_REQUESTS,
        });
    }

    if let Some(len) = resp.content_length()
        && len > max_bytes
    {
        return Err(SingleFetchError::retryable(format!(
            "response body exceeds limit ({len} bytes > {max_bytes} bytes)"
        )));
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
            return Err(SingleFetchError::retryable(format!(
                "response body exceeded max size limit ({max_bytes} bytes)"
            )));
        }
        raw_bytes.extend_from_slice(&bytes);
    }

    String::from_utf8(raw_bytes).map_err(|err| {
        SingleFetchError::retryable(format!("response body is not valid utf-8: {err}"))
    })
}

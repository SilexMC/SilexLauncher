//! Modrinth v2 HTTP 传输、限流感知重试、响应体上限与参数校验辅助函数。

use std::time::Duration;

use reqwest::{Method, Response, StatusCode, header};
use serde::Serialize;
use serde::de::DeserializeOwned;
use tokio_util::sync::CancellationToken;
use tracing::debug;
use url::Url;

use crate::error::{ContentError, Result};
use crate::modrinth::client::{CacheValidators, ConditionalResponse};
use crate::modrinth::model::HashAlgorithmKind;

/// 内部 HTTP 重试配置切片。
#[derive(Debug, Clone)]
pub(super) struct RetryPolicy {
    pub(super) max_retries: usize,
    pub(super) initial_backoff: Duration,
    pub(super) max_backoff: Duration,
    pub(super) max_response_bytes: usize,
    pub(super) request_timeout: Duration,
}

/// 单次 JSON HTTP 请求调用参数。
pub(super) struct JsonRequest<'a, B> {
    pub(super) method: Method,
    pub(super) url: Url,
    pub(super) body: Option<&'a B>,
    pub(super) validators: Option<&'a CacheValidators>,
    pub(super) cancel: CancellationToken,
    pub(super) fast_fallback: bool,
}

/// 发送请求并解析为可选条件 JSON（HTTP 404 返回 `Ok(None)`，HTTP 304 返回 `NotModified`）。
///
/// 当 `fast_fallback` 为 `true`（存在后续候选镜像/官方源）时：
/// - 遇到 HTTP 429、5xx、408 或传输层错误均不在当前源上重试退避，立即返回错误，
///   由调用方立刻切源并向镜像健康追踪器上报失败。
pub(super) async fn request_json_optional<T: DeserializeOwned, B: Serialize>(
    client: &reqwest::Client,
    policy: &RetryPolicy,
    request: JsonRequest<'_, B>,
) -> Result<Option<ConditionalResponse<T>>> {
    let JsonRequest {
        method,
        url,
        body,
        validators,
        cancel,
        fast_fallback,
    } = request;
    let max_attempts = policy.max_retries.saturating_add(1);
    for attempt in 0..max_attempts {
        if cancel.is_cancelled() {
            return Err(ContentError::Core(silex_core::CoreError::Cancelled));
        }

        let mut req = client.request(method.clone(), url.clone());
        if !policy.request_timeout.is_zero() {
            req = req.timeout(policy.request_timeout);
        }
        if let Some(v) = validators {
            if let Some(etag) = v.etag.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                req = req.header(header::IF_NONE_MATCH, etag);
            }
            if let Some(last_modified) = v
                .last_modified
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                req = req.header(header::IF_MODIFIED_SINCE, last_modified);
            }
        }
        if let Some(payload) = body {
            req = req.json(payload);
        }

        let resp = tokio::select! {
            biased;
            () = cancel.cancelled() => {
                return Err(ContentError::Core(silex_core::CoreError::Cancelled));
            }
            result = req.send() => result,
        };

        match resp {
            Ok(response) => {
                let status = response.status();
                if status == StatusCode::NOT_FOUND {
                    return Ok(None);
                }
                if status == StatusCode::NOT_MODIFIED {
                    let etag = extract_header(response.headers(), header::ETAG);
                    let last_modified = extract_header(response.headers(), header::LAST_MODIFIED);
                    return Ok(Some(ConditionalResponse::NotModified {
                        etag,
                        last_modified,
                    }));
                }
                if status.is_success() {
                    let etag = extract_header(response.headers(), header::ETAG);
                    let last_modified = extract_header(response.headers(), header::LAST_MODIFIED);
                    let bytes =
                        read_bounded_body(response, policy.max_response_bytes, &url, &cancel)
                            .await?;
                    let parsed = serde_json::from_slice(&bytes)
                        .map_err(|err| api_err(Some(status.as_u16()), &url, err))?;
                    return Ok(Some(ConditionalResponse::Modified {
                        value: parsed,
                        etag,
                        last_modified,
                    }));
                }

                let retryable = !fast_fallback && should_retry_status(status);
                if attempt + 1 < max_attempts && retryable {
                    let delay = retry_delay(
                        response.headers(),
                        attempt,
                        policy.initial_backoff,
                        policy.max_backoff,
                    );
                    debug!(
                        status = status.as_u16(),
                        attempt = attempt + 1,
                        delay_ms = delay.as_millis() as u64,
                        "Modrinth API 触发限流或瞬态错误，准备重试"
                    );
                    sleep_cancellable(delay, &cancel).await?;
                    continue;
                }

                return Err(ContentError::ModrinthApi {
                    status: Some(status.as_u16()),
                    url: url.to_string(),
                    detail: format!("unexpected http status {status}"),
                });
            }
            Err(err) => {
                if !fast_fallback
                    && attempt + 1 < max_attempts
                    && is_retryable_transport_error(&err)
                {
                    let delay =
                        exponential_backoff(attempt, policy.initial_backoff, policy.max_backoff);
                    sleep_cancellable(delay, &cancel).await?;
                    continue;
                }
                return Err(api_err(err.status().map(|s| s.as_u16()), &url, err));
            }
        }
    }

    Err(ContentError::ModrinthApi {
        status: None,
        url: url.to_string(),
        detail: "exhausted retry attempts".to_owned(),
    })
}

/// 校验并清理项目 ID / slug / 版本 ID 路径片段，杜绝路径注入与控制字符。
pub(crate) fn validate_path_token<'a>(label: &str, raw: &'a str) -> Result<&'a str> {
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || trimmed == "."
        || trimmed == ".."
        || trimmed.contains('/')
        || trimmed.contains('\\')
        || trimmed.contains('?')
        || trimmed.contains('#')
        || trimmed.contains('%')
        || trimmed.chars().any(|c| c.is_control() || c.is_whitespace())
    {
        return Err(ContentError::InvalidMetadata {
            detail: format!("invalid modrinth {label}: {raw}"),
        });
    }
    Ok(trimmed)
}

/// 校验并规范化文件摘要字符串。
pub(super) fn validate_hash_token(raw: &str, algorithm: HashAlgorithmKind) -> Result<String> {
    let trimmed = raw.trim();
    let expected_len = match algorithm {
        HashAlgorithmKind::Sha1 => 40,
        HashAlgorithmKind::Sha512 => 128,
    };
    if trimmed.len() != expected_len || !trimmed.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(ContentError::InvalidHash {
            algorithm: algorithm.as_str(),
            value: trimmed.to_owned(),
        });
    }
    Ok(trimmed.to_ascii_lowercase())
}

/// 批量校验并规范化哈希数组（跳过纯空白项）。
pub(super) fn normalize_hashes(
    hashes: &[String],
    algorithm: HashAlgorithmKind,
) -> Result<Vec<String>> {
    let mut out = Vec::with_capacity(hashes.len());
    for raw in hashes {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            continue;
        }
        out.push(validate_hash_token(trimmed, algorithm)?);
    }
    Ok(out)
}

/// 裁剪并过滤空白字符串项。
pub(super) fn clean_tokens(items: &[String]) -> Vec<String> {
    items
        .iter()
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .collect()
}

/// 判断 HTTP 状态码是否可重试。
fn should_retry_status(status: StatusCode) -> bool {
    status == StatusCode::TOO_MANY_REQUESTS
        || status == StatusCode::REQUEST_TIMEOUT
        || status.is_server_error()
}

/// 判断传输层错误是否属于瞬态可重试错误。
fn is_retryable_transport_error(err: &reqwest::Error) -> bool {
    err.is_timeout() || err.is_connect() || err.is_request()
}

/// 计算重试等待时长（优先遵循 Modrinth `X-Ratelimit-Reset` 或 `Retry-After` 头）。
fn retry_delay(
    headers: &header::HeaderMap,
    attempt: usize,
    initial: Duration,
    max: Duration,
) -> Duration {
    for name in ["x-ratelimit-reset", "retry-after"] {
        if let Some(value) = headers.get(name).and_then(|v| v.to_str().ok())
            && let Ok(secs) = value.trim().parse::<u64>()
        {
            return Duration::from_secs(secs).min(max);
        }
    }
    exponential_backoff(attempt, initial, max)
}

/// 指数退避等待计算。
fn exponential_backoff(attempt: usize, initial: Duration, max: Duration) -> Duration {
    let shift = u32::try_from(attempt).unwrap_or(u32::MAX).min(16);
    let factor = 1u32.checked_shl(shift).unwrap_or(u32::MAX);
    initial.saturating_mul(factor).min(max)
}

/// 可响应取消令牌的异步休眠。
async fn sleep_cancellable(delay: Duration, cancel: &CancellationToken) -> Result<()> {
    if delay.is_zero() {
        return Ok(());
    }
    tokio::select! {
        biased;
        () = cancel.cancelled() => Err(ContentError::Core(silex_core::CoreError::Cancelled)),
        () = tokio::time::sleep(delay) => Ok(()),
    }
}

/// 流式读取响应体并强制执行字节上限，防止异常响应导致内存耗尽。
async fn read_bounded_body(
    mut response: Response,
    max_bytes: usize,
    url: &Url,
    cancel: &CancellationToken,
) -> Result<Vec<u8>> {
    let status = response.status().as_u16();
    if let Some(len) = response.content_length()
        && len > max_bytes as u64
    {
        return Err(ContentError::ModrinthApi {
            status: Some(status),
            url: url.to_string(),
            detail: format!("response body exceeds limit ({len} > {max_bytes})"),
        });
    }

    let mut buffer = Vec::new();
    loop {
        let next_chunk = tokio::select! {
            biased;
            () = cancel.cancelled() => {
                return Err(ContentError::Core(silex_core::CoreError::Cancelled));
            }
            chunk = response.chunk() => chunk.map_err(|err| api_err(Some(status), url, err))?,
        };
        let Some(chunk) = next_chunk else {
            break;
        };
        if buffer.len().saturating_add(chunk.len()) > max_bytes {
            return Err(ContentError::ModrinthApi {
                status: Some(status),
                url: url.to_string(),
                detail: format!("response body exceeds limit ({max_bytes} bytes)"),
            });
        }
        buffer.extend_from_slice(&chunk);
    }
    Ok(buffer)
}

/// 提取非空 UTF-8 响应头值。
fn extract_header(headers: &header::HeaderMap, name: header::HeaderName) -> Option<String> {
    headers
        .get(name)
        .and_then(|v| v.to_str().ok())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
}

/// 包装 Modrinth API 错误。
pub(super) fn api_err(status: Option<u16>, url: &Url, err: impl std::fmt::Display) -> ContentError {
    ContentError::ModrinthApi {
        status,
        url: url.to_string(),
        detail: err.to_string(),
    }
}

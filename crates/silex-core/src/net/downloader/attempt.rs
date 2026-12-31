//! 单 URL 流式下载、`.part` 原子写盘、摘要校验与多源回退重试逻辑。

use std::path::Path;
use std::time::{Duration, Instant};

use tokio::io::AsyncWriteExt as _;
use tokio_util::sync::CancellationToken;
use tracing::{debug, warn};

use crate::error::{CoreError, Result};
use crate::net::downloader::progress::{DownloadProgressEvent, ProgressCallback, emit_progress};
use crate::net::downloader::types::{
    AttemptError, DownloadOutcome, DownloadTask, DownloaderConfig, backoff_duration,
    is_retryable_status, part_file_path,
};
use crate::net::hash::StreamingHasher;
use crate::net::mirror::MirrorProvider;

/// 多源回退下载上下文。
pub(super) struct FallbackDownloadContext<'a> {
    pub client: &'a reqwest::Client,
    pub mirror: &'a dyn MirrorProvider,
    pub config: &'a DownloaderConfig,
    pub cancel: CancellationToken,
    pub progress: Option<&'a ProgressCallback>,
}

/// 按候选源顺序与指数退避重试策略执行单文件下载，并向镜像路由器回传健康状态。
pub(super) async fn download_with_fallback(
    ctx: FallbackDownloadContext<'_>,
    task: &DownloadTask,
    candidates: &[String],
) -> Result<DownloadOutcome> {
    let FallbackDownloadContext {
        client,
        mirror,
        config,
        cancel,
        progress,
    } = ctx;
    let mut attempt_count = 0usize;
    let mut last_error: Option<AttemptError> = None;
    let mut last_url: Option<&str> = None;

    for round in 0..=config.max_retries {
        let mut any_retryable = false;

        for (idx, candidate_url) in candidates.iter().enumerate() {
            if cancel.is_cancelled() {
                return Err(CoreError::Cancelled);
            }
            attempt_count += 1;
            match attempt_single_url(
                client,
                config.progress_min_interval,
                task,
                candidate_url,
                &cancel,
                progress,
            )
            .await
            {
                Ok((outcome, latency)) => {
                    mirror.report_success(candidate_url, latency);
                    return Ok(outcome);
                }
                Err(AttemptError::Cancelled) => return Err(CoreError::Cancelled),
                Err(AttemptError::Io { path, source }) => {
                    warn!(
                        url = %candidate_url,
                        destination = %task.destination.display(),
                        io_path = %path.display(),
                        attempt = attempt_count,
                        error = %source,
                        "本地文件系统 I/O 失败，立即中止下载且不回退或重试"
                    );
                    return Err(CoreError::Io { path, source });
                }
                Err(err) => {
                    if let Some(is_rate_limited) = err.mirror_failure_report() {
                        mirror.report_failure(candidate_url, is_rate_limited);
                    }
                    let retryable = err.is_retryable();
                    any_retryable |= retryable;
                    let reason = err.summary();
                    let will_retry =
                        idx + 1 < candidates.len() || (round < config.max_retries && any_retryable);
                    warn!(
                        url = %candidate_url,
                        destination = %task.destination.display(),
                        attempt = attempt_count,
                        reason = %reason,
                        "单次下载尝试失败"
                    );
                    if will_retry {
                        emit_progress(
                            progress,
                            DownloadProgressEvent::Retrying {
                                destination: task.destination.clone(),
                                failed_url: candidate_url.clone(),
                                attempt: attempt_count,
                                reason,
                            },
                        );
                    }
                    last_url = Some(candidate_url.as_str());
                    last_error = Some(err);
                }
            }
        }

        if !any_retryable || round == config.max_retries {
            break;
        }

        let delay = backoff_duration(config.initial_backoff, config.max_backoff, round);
        debug!(
            destination = %task.destination.display(),
            round = round + 1,
            delay_ms = delay.as_millis(),
            "等待指数退避后开始下一轮下载重试"
        );
        tokio::select! {
            biased;
            () = cancel.cancelled() => return Err(CoreError::Cancelled),
            () = tokio::time::sleep(delay) => {}
        }
    }

    let final_url = last_url.unwrap_or(&task.official_url).to_owned();
    let dest = task.destination.clone();
    Err(match last_error {
        Some(err) => err.into_core_error(final_url, dest),
        None => CoreError::DownloadFailed {
            url: final_url,
            path: dest,
            detail: "download failed without diagnostic error".to_owned(),
        },
    })
}

/// 针对单个候选 URL 发起 HTTP 请求、流式写入 `.part`、校验摘要并原子替换目标文件。
///
/// 成功时同时返回响应首字节延迟（TTFB），用于向镜像健康追踪器上报与文件大小无关的网络延迟。
async fn attempt_single_url(
    client: &reqwest::Client,
    progress_min_interval: Duration,
    task: &DownloadTask,
    url: &str,
    cancel: &CancellationToken,
    progress: Option<&ProgressCallback>,
) -> std::result::Result<(DownloadOutcome, Duration), AttemptError> {
    let started = Instant::now();
    let response = tokio::select! {
        biased;
        () = cancel.cancelled() => return Err(AttemptError::Cancelled),
        res = client.get(url).send() => {
            res.map_err(|err| AttemptError::Transport(err.to_string()))?
        }
    };
    let ttfb = started.elapsed();

    let status = response.status();
    if !status.is_success() {
        return Err(AttemptError::HttpStatus {
            status,
            retryable: is_retryable_status(status),
        });
    }

    let total_bytes = task.expected_size.or_else(|| response.content_length());
    emit_progress(
        progress,
        DownloadProgressEvent::Started {
            destination: task.destination.clone(),
            url: url.to_owned(),
            total_bytes,
        },
    );

    let part_path = part_file_path(&task.destination);
    let stream_res = stream_response_to_part(
        response,
        StreamPartContext {
            task,
            part_path: &part_path,
            total_bytes,
            progress_min_interval,
            cancel,
            progress,
        },
    )
    .await;
    let (bytes, actual_hash) = match stream_res {
        Ok(result) => result,
        Err(err) => {
            let _ = tokio::fs::remove_file(&part_path).await;
            return Err(err);
        }
    };

    if let Some(expected_size) = task.expected_size
        && bytes != expected_size
    {
        let _ = tokio::fs::remove_file(&part_path).await;
        return Err(AttemptError::SizeMismatch {
            expected: expected_size,
            actual: bytes,
        });
    }

    if let (Some(expected), Some(actual)) = (&task.expected_hash, actual_hash)
        && !expected.matches(&actual)
    {
        let _ = tokio::fs::remove_file(&part_path).await;
        return Err(AttemptError::HashMismatch {
            expected: expected.hex.clone(),
            actual,
        });
    }

    if let Err(source) = tokio::fs::rename(&part_path, &task.destination).await {
        let _ = tokio::fs::remove_file(&part_path).await;
        return Err(io_attempt_err(&task.destination, source));
    }

    emit_progress(
        progress,
        DownloadProgressEvent::Completed {
            destination: task.destination.clone(),
            bytes,
            source_url: url.to_owned(),
        },
    );
    Ok((
        DownloadOutcome {
            destination: task.destination.clone(),
            bytes,
            skipped: false,
            source_url: Some(url.to_owned()),
        },
        ttfb,
    ))
}

struct StreamPartContext<'a> {
    task: &'a DownloadTask,
    part_path: &'a Path,
    total_bytes: Option<u64>,
    progress_min_interval: Duration,
    cancel: &'a CancellationToken,
    progress: Option<&'a ProgressCallback>,
}

/// 将 HTTP 响应流式写入 `.part` 临时文件并同步计算摘要与节流进度。
async fn stream_response_to_part(
    mut response: reqwest::Response,
    ctx: StreamPartContext<'_>,
) -> std::result::Result<(u64, Option<String>), AttemptError> {
    let StreamPartContext {
        task,
        part_path,
        total_bytes,
        progress_min_interval,
        cancel,
        progress,
    } = ctx;
    if let Some(parent) = task.destination.parent()
        && !parent.as_os_str().is_empty()
    {
        tokio::fs::create_dir_all(parent)
            .await
            .map_err(|source| io_attempt_err(parent, source))?;
    }

    let mut file = tokio::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(part_path)
        .await
        .map_err(|source| io_attempt_err(part_path, source))?;
    let mut hasher = task
        .expected_hash
        .as_ref()
        .map(|expected| StreamingHasher::new(expected.algorithm));
    let mut downloaded_bytes = 0u64;
    let mut last_emit = Instant::now();

    loop {
        let chunk = tokio::select! {
            biased;
            () = cancel.cancelled() => return Err(AttemptError::Cancelled),
            next = response.chunk() => {
                next.map_err(|err| AttemptError::Transport(err.to_string()))?
            }
        };
        let Some(bytes) = chunk else {
            break;
        };
        file.write_all(&bytes)
            .await
            .map_err(|source| io_attempt_err(part_path, source))?;
        if let Some(ref mut state) = hasher {
            state.update(&bytes);
        }
        downloaded_bytes = downloaded_bytes.saturating_add(bytes.len() as u64);

        if last_emit.elapsed() >= progress_min_interval {
            emit_progress(
                progress,
                DownloadProgressEvent::Progress {
                    destination: task.destination.clone(),
                    downloaded_bytes,
                    total_bytes,
                },
            );
            last_emit = Instant::now();
        }
    }

    file.flush()
        .await
        .map_err(|s| io_attempt_err(part_path, s))?;
    file.sync_data()
        .await
        .map_err(|s| io_attempt_err(part_path, s))?;
    // 显式关闭文件句柄，避免 Windows 下重命名或清理 `.part` 文件时触发占用冲突。
    drop(file);

    Ok((downloaded_bytes, hasher.map(StreamingHasher::finalize_hex)))
}

/// 包装单次下载尝试中的路径 I/O 错误。
fn io_attempt_err(path: &Path, source: std::io::Error) -> AttemptError {
    AttemptError::Io {
        path: path.to_path_buf(),
        source,
    }
}

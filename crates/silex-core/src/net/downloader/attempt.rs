//! 单 URL 流式下载、HTTP `Range` 断点续传、低速假死检测、`.part` 原子写盘与多源回退重试逻辑。

use std::path::Path;
use std::time::{Duration, Instant};

use reqwest::StatusCode;
use tokio::io::AsyncWriteExt as _;
use tokio_util::sync::CancellationToken;
use tracing::{debug, warn};

use crate::error::{CoreError, Result};
use crate::net::adaptive::AdaptiveConcurrency;
use crate::net::downloader::progress::{DownloadProgressEvent, ProgressCallback, emit_progress};
use crate::net::downloader::types::{
    AttemptError, DownloadOutcome, DownloadTask, DownloaderConfig, backoff_duration,
    is_retryable_status, part_file_path,
};
use crate::net::hash::{StreamingHasher, hash_file};
use crate::net::mirror::MirrorProvider;
use crate::net::stream_guard::{StallGuard, StallGuardConfig, parse_content_range_start};

/// 多源回退下载上下文。
pub(super) struct FallbackDownloadContext<'a> {
    pub client: &'a reqwest::Client,
    pub mirror: &'a dyn MirrorProvider,
    pub config: &'a DownloaderConfig,
    pub cancel: CancellationToken,
    pub progress: Option<&'a ProgressCallback>,
    pub adaptive: Option<&'a AdaptiveConcurrency>,
}

/// 按候选源顺序与指数退避重试策略执行单文件下载，支持跨重试/跨源复用 `.part` 续传，
/// 并向镜像路由器与自适应并发控制器回传网络健康信号。
pub(super) async fn download_with_fallback(
    ctx: FallbackDownloadContext<'_>,
    task: &DownloadTask,
) -> Result<DownloadOutcome> {
    let part_path = part_file_path(&task.destination);
    let mut resume_offset = 0u64;
    let result = download_with_fallback_inner(ctx, task, &part_path, &mut resume_offset).await;
    if result.is_err() {
        drop(tokio::fs::remove_file(&part_path).await);
    }
    result
}

/// 执行多轮回退下载主循环；外层负责在返回 `Err` 时统一清理 `.part` 临时文件。
async fn download_with_fallback_inner(
    ctx: FallbackDownloadContext<'_>,
    task: &DownloadTask,
    part_path: &Path,
    resume_offset: &mut u64,
) -> Result<DownloadOutcome> {
    let FallbackDownloadContext {
        client,
        mirror,
        config,
        cancel,
        progress,
        adaptive,
    } = ctx;
    let mut attempt_count = 0usize;
    let mut last_error: Option<AttemptError> = None;
    let mut last_url: Option<String> = None;

    for round in 0..=config.max_retries {
        let candidates = mirror.resolve_candidates(task.kind, &task.official_url)?;
        if candidates.is_empty() {
            return Err(CoreError::InvalidConfig {
                detail: format!(
                    "mirror provider returned no candidates for '{}'",
                    task.official_url
                ),
            });
        }
        let mut any_retryable = false;

        for (idx, candidate_url) in candidates.iter().enumerate() {
            if cancel.is_cancelled() {
                return Err(CoreError::Cancelled);
            }
            attempt_count += 1;
            match attempt_single_url(
                SingleAttemptContext {
                    client,
                    progress_min_interval: config.progress_min_interval,
                    task,
                    url: candidate_url,
                    part_path,
                    cancel: &cancel,
                    progress,
                },
                resume_offset,
            )
            .await
            {
                Ok((outcome, latency)) => {
                    mirror.report_success(candidate_url, latency);
                    if let Some(ctrl) = adaptive {
                        ctrl.record_success();
                    }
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
                    if err.is_congestion()
                        && let Some(ctrl) = adaptive
                    {
                        ctrl.record_congestion();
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
                    last_url = Some(candidate_url.clone());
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

    let final_url = last_url.unwrap_or_else(|| task.official_url.clone());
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

/// 单次候选 URL 尝试的只读上下文。
struct SingleAttemptContext<'a> {
    client: &'a reqwest::Client,
    progress_min_interval: Duration,
    task: &'a DownloadTask,
    url: &'a str,
    part_path: &'a Path,
    cancel: &'a CancellationToken,
    progress: Option<&'a ProgressCallback>,
}

/// 针对单个候选 URL 发起 HTTP 请求（支持 `Range` 续传）、流式写入 `.part`、校验摘要并原子替换目标文件。
///
/// 成功时同时返回响应首字节延迟（TTFB），用于向镜像健康追踪器上报与文件大小无关的网络延迟。
async fn attempt_single_url(
    ctx: SingleAttemptContext<'_>,
    resume_offset: &mut u64,
) -> std::result::Result<(DownloadOutcome, Duration), AttemptError> {
    if *resume_offset > 0 {
        let actual_len = tokio::fs::metadata(ctx.part_path)
            .await
            .ok()
            .and_then(|meta| meta.is_file().then_some(meta.len()));
        if actual_len != Some(*resume_offset) {
            *resume_offset = 0;
            drop(tokio::fs::remove_file(ctx.part_path).await);
        }
    }

    let mut request = ctx.client.get(ctx.url);
    if *resume_offset > 0 {
        request = request.header(reqwest::header::RANGE, format!("bytes={}-", *resume_offset));
    }

    let started = Instant::now();
    let response = tokio::select! {
        biased;
        () = ctx.cancel.cancelled() => return Err(AttemptError::Cancelled),
        res = request.send() => {
            res.map_err(|err| AttemptError::Transport(err.to_string()))?
        }
    };
    let ttfb = started.elapsed();

    let status = response.status();
    let initial_offset = match status {
        StatusCode::PARTIAL_CONTENT => {
            let parsed_start = response
                .headers()
                .get(reqwest::header::CONTENT_RANGE)
                .and_then(|val| val.to_str().ok())
                .and_then(parse_content_range_start);
            if parsed_start != Some(*resume_offset) {
                *resume_offset = 0;
                drop(tokio::fs::remove_file(ctx.part_path).await);
                return Err(AttemptError::Transport(
                    "invalid Content-Range header for resumed download".to_owned(),
                ));
            }
            *resume_offset
        }
        StatusCode::OK => {
            *resume_offset = 0;
            0
        }
        StatusCode::RANGE_NOT_SATISFIABLE => {
            *resume_offset = 0;
            drop(tokio::fs::remove_file(ctx.part_path).await);
            return Err(AttemptError::HttpStatus {
                status,
                retryable: is_retryable_status(status),
            });
        }
        _ if !status.is_success() => {
            return Err(AttemptError::HttpStatus {
                status,
                retryable: is_retryable_status(status),
            });
        }
        _ => {
            *resume_offset = 0;
            0
        }
    };

    let total_bytes = ctx.task.expected_size.or_else(|| {
        response
            .content_length()
            .map(|len| initial_offset.saturating_add(len))
    });
    emit_progress(
        ctx.progress,
        DownloadProgressEvent::Started {
            destination: ctx.task.destination.clone(),
            url: ctx.url.to_owned(),
            total_bytes,
        },
    );

    let (bytes, actual_hash) = stream_response_to_part(
        response,
        StreamPartContext {
            task: ctx.task,
            part_path: ctx.part_path,
            initial_offset,
            total_bytes,
            progress_min_interval: ctx.progress_min_interval,
            cancel: ctx.cancel,
            progress: ctx.progress,
        },
        resume_offset,
    )
    .await?;

    if let Some(expected_size) = ctx.task.expected_size
        && bytes != expected_size
    {
        *resume_offset = 0;
        drop(tokio::fs::remove_file(ctx.part_path).await);
        return Err(AttemptError::SizeMismatch {
            expected: expected_size,
            actual: bytes,
        });
    }

    if let (Some(expected), Some(actual)) = (&ctx.task.expected_hash, actual_hash)
        && !expected.matches(&actual)
    {
        *resume_offset = 0;
        drop(tokio::fs::remove_file(ctx.part_path).await);
        return Err(AttemptError::HashMismatch {
            expected: expected.hex.clone(),
            actual,
        });
    }

    if let Err(source) = tokio::fs::rename(ctx.part_path, &ctx.task.destination).await {
        *resume_offset = 0;
        drop(tokio::fs::remove_file(ctx.part_path).await);
        return Err(io_attempt_err(&ctx.task.destination, source));
    }

    emit_progress(
        ctx.progress,
        DownloadProgressEvent::Completed {
            destination: ctx.task.destination.clone(),
            bytes,
            source_url: ctx.url.to_owned(),
        },
    );
    Ok((
        DownloadOutcome {
            destination: ctx.task.destination.clone(),
            bytes,
            skipped: false,
            source_url: Some(ctx.url.to_owned()),
        },
        ttfb,
    ))
}

struct StreamPartContext<'a> {
    task: &'a DownloadTask,
    part_path: &'a Path,
    initial_offset: u64,
    total_bytes: Option<u64>,
    progress_min_interval: Duration,
    cancel: &'a CancellationToken,
    progress: Option<&'a ProgressCallback>,
}

/// 将 HTTP 响应流式写入 `.part` 临时文件，集成低速假死检测、断点进度留存与摘要计算。
async fn stream_response_to_part(
    mut response: reqwest::Response,
    ctx: StreamPartContext<'_>,
    resume_offset: &mut u64,
) -> std::result::Result<(u64, Option<String>), AttemptError> {
    let StreamPartContext {
        task,
        part_path,
        initial_offset,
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

    let mut file = if initial_offset > 0 {
        tokio::fs::OpenOptions::new()
            .write(true)
            .append(true)
            .open(part_path)
            .await
            .map_err(|source| io_attempt_err(part_path, source))?
    } else {
        tokio::fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .open(part_path)
            .await
            .map_err(|source| io_attempt_err(part_path, source))?
    };

    let mut hasher = if initial_offset == 0 {
        task.expected_hash
            .as_ref()
            .map(|expected| StreamingHasher::new(expected.algorithm))
    } else {
        None
    };
    let mut downloaded_bytes = initial_offset;
    let mut last_emit = Instant::now();
    let mut guard = StallGuard::new(StallGuardConfig::default());

    loop {
        let stall_deadline = guard.next_check_deadline();
        let chunk = tokio::select! {
            biased;
            () = cancel.cancelled() => return Err(AttemptError::Cancelled),
            next = response.chunk() => match next {
                Ok(chunk) => chunk,
                Err(err) => {
                    flush_and_close(file, part_path).await?;
                    *resume_offset = downloaded_bytes;
                    return Err(AttemptError::Transport(err.to_string()));
                }
            },
            () = wait_until_deadline(stall_deadline) => {
                if let Some(bytes_per_sec) = guard.check_at(Instant::now()) {
                    flush_and_close(file, part_path).await?;
                    *resume_offset = downloaded_bytes;
                    return Err(AttemptError::Stalled { bytes_per_sec });
                }
                continue;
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

        if let Some(bytes_per_sec) = guard.record_bytes_at(bytes.len() as u64, Instant::now()) {
            flush_and_close(file, part_path).await?;
            *resume_offset = downloaded_bytes;
            return Err(AttemptError::Stalled { bytes_per_sec });
        }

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

    flush_and_close(file, part_path).await?;

    let actual_hash = if let Some(state) = hasher {
        Some(state.finalize_hex())
    } else if let Some(expected) = &task.expected_hash {
        let hex = hash_file(part_path, expected.algorithm)
            .await
            .map_err(|err| match err {
                CoreError::Io { path, source } => AttemptError::Io { path, source },
                other => AttemptError::Transport(other.to_string()),
            })?;
        Some(hex)
    } else {
        None
    };

    Ok((downloaded_bytes, actual_hash))
}

/// 刷新并显式关闭 `.part` 文件句柄，避免 Windows 下重命名、续写或清理时触发占用冲突。
async fn flush_and_close(
    mut file: tokio::fs::File,
    part_path: &Path,
) -> std::result::Result<(), AttemptError> {
    file.flush()
        .await
        .map_err(|s| io_attempt_err(part_path, s))?;
    file.sync_data()
        .await
        .map_err(|s| io_attempt_err(part_path, s))?;
    drop(file);
    Ok(())
}

/// 等待至下一次低速检测目标时刻；若低速检测关闭则永久挂起。
async fn wait_until_deadline(deadline: Option<Instant>) {
    match deadline {
        Some(target) => tokio::time::sleep_until(tokio::time::Instant::from_std(target)).await,
        None => std::future::pending::<()>().await,
    }
}

/// 包装单次下载尝试中的路径 I/O 错误。
fn io_attempt_err(path: &Path, source: std::io::Error) -> AttemptError {
    AttemptError::Io {
        path: path.to_path_buf(),
        source,
    }
}

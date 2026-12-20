//! 多源并发原子下载器（支持流式 SHA1/SHA256 校验、镜像回退、指数退避与取消清理）。

use std::path::PathBuf;
use std::sync::Arc;

use tokio::sync::Semaphore;
use tokio::task::JoinSet;
use tokio_util::sync::CancellationToken;
use tracing::{debug, warn};

use crate::error::{CoreError, Result};
use crate::net::download_types::{
    AttemptError, backoff_duration, emit_progress, io_err, is_retryable_status,
    stream_response_to_part,
};
pub use crate::net::download_types::{
    DEFAULT_INITIAL_BACKOFF, DEFAULT_MAX_BACKOFF, DEFAULT_MAX_CONCURRENCY, DEFAULT_MAX_RETRIES,
    DEFAULT_PROGRESS_INTERVAL, DownloadOutcome, DownloadProgressEvent, DownloadTask,
    DownloaderConfig, ProgressCallback, part_file_path,
};
use crate::net::hash::verify_file;
use crate::net::mirror::MirrorProvider;

/// 多源并发 SHA1/SHA256 原子下载器。
#[derive(Clone)]
pub struct Downloader {
    client: reqwest::Client,
    mirror: Arc<dyn MirrorProvider>,
    config: DownloaderConfig,
}

impl Downloader {
    /// 使用共享 HTTP 客户端、镜像源路由器与下载器配置构造下载器。
    pub fn new(
        client: reqwest::Client,
        mirror: Arc<dyn MirrorProvider>,
        config: DownloaderConfig,
    ) -> Result<Self> {
        if config.max_concurrency == 0 {
            return Err(CoreError::InvalidConfig {
                detail: "max_concurrency must be at least 1".to_owned(),
            });
        }
        Ok(Self {
            client,
            mirror,
            config,
        })
    }

    /// 返回当前生效的下载器配置。
    pub fn config(&self) -> &DownloaderConfig {
        &self.config
    }

    /// 下载单个文件：支持已校验文件秒跳过、多源自动回退重试、`.part` 原子写盘与取消清理。
    pub async fn download_file(
        &self,
        task: &DownloadTask,
        cancel: CancellationToken,
        progress: Option<ProgressCallback>,
    ) -> Result<DownloadOutcome> {
        if cancel.is_cancelled() {
            return Err(CoreError::Cancelled);
        }

        if verify_file(
            &task.destination,
            task.expected_size,
            task.expected_hash.as_ref(),
        )
        .await?
        {
            let bytes = tokio::fs::metadata(&task.destination)
                .await
                .map_err(|source| io_err(&task.destination, source))?
                .len();
            emit_progress(
                progress.as_ref(),
                DownloadProgressEvent::Skipped {
                    destination: task.destination.clone(),
                    bytes,
                },
            );
            return Ok(DownloadOutcome {
                destination: task.destination.clone(),
                bytes,
                skipped: true,
                source_url: None,
            });
        }

        let candidates = self
            .mirror
            .resolve_candidates(task.kind, &task.official_url)?;
        if candidates.is_empty() {
            return Err(CoreError::InvalidConfig {
                detail: format!(
                    "mirror provider returned no candidates for '{}'",
                    task.official_url
                ),
            });
        }

        self.download_with_fallback(task, &candidates, cancel, progress.as_ref())
            .await
    }

    /// 并发下载一批文件，按 `max_concurrency` 限流并按输入顺序返回结果。
    ///
    /// 任意单任务失败或外部取消时，会立即取消其余在途任务并等待它们清理 `.part` 临时文件。
    pub async fn download_batch(
        &self,
        tasks: Vec<DownloadTask>,
        cancel: CancellationToken,
        progress: Option<ProgressCallback>,
    ) -> Result<Vec<DownloadOutcome>> {
        if cancel.is_cancelled() {
            return Err(CoreError::Cancelled);
        }
        if tasks.is_empty() {
            return Ok(Vec::new());
        }

        let total = tasks.len();
        let semaphore = Arc::new(Semaphore::new(self.config.max_concurrency));
        let batch_cancel = cancel.child_token();
        let mut join_set = JoinSet::new();

        for (index, task) in tasks.into_iter().enumerate() {
            let downloader = self.clone();
            let permit_pool = Arc::clone(&semaphore);
            let task_cancel = batch_cancel.clone();
            let task_progress = progress.clone();

            join_set.spawn(async move {
                let _permit = tokio::select! {
                    biased;
                    () = task_cancel.cancelled() => return Err(CoreError::Cancelled),
                    acquired = permit_pool.acquire_owned() => {
                        acquired.map_err(|_| CoreError::Cancelled)?
                    }
                };
                let outcome = downloader
                    .download_file(&task, task_cancel, task_progress)
                    .await?;
                Ok::<(usize, DownloadOutcome), CoreError>((index, outcome))
            });
        }

        let mut results: Vec<Option<DownloadOutcome>> = vec![None; total];
        let mut first_error: Option<CoreError> = None;

        while let Some(joined) = join_set.join_next().await {
            match joined {
                Ok(Ok((index, outcome))) => {
                    if let Some(slot) = results.get_mut(index) {
                        *slot = Some(outcome);
                    }
                }
                Ok(Err(err)) => {
                    if first_error.is_none() {
                        first_error = Some(err);
                        batch_cancel.cancel();
                    }
                }
                Err(join_err) => {
                    if first_error.is_none() {
                        first_error = Some(CoreError::DownloadFailed {
                            url: String::new(),
                            path: PathBuf::new(),
                            detail: format!("download worker task failed: {join_err}"),
                        });
                        batch_cancel.cancel();
                    }
                }
            }
        }

        if let Some(err) = first_error {
            return Err(err);
        }
        Ok(results.into_iter().flatten().collect())
    }

    /// 按候选源顺序与指数退避重试策略执行单文件下载。
    async fn download_with_fallback(
        &self,
        task: &DownloadTask,
        candidates: &[String],
        cancel: CancellationToken,
        progress: Option<&ProgressCallback>,
    ) -> Result<DownloadOutcome> {
        let mut attempt_count = 0usize;
        let mut last_error: Option<AttemptError> = None;
        let mut last_url = task.official_url.clone();

        for round in 0..=self.config.max_retries {
            let mut any_retryable = false;

            for (idx, candidate_url) in candidates.iter().enumerate() {
                if cancel.is_cancelled() {
                    return Err(CoreError::Cancelled);
                }
                attempt_count += 1;
                match self
                    .attempt_single_url(task, candidate_url, &cancel, progress)
                    .await
                {
                    Ok(outcome) => return Ok(outcome),
                    Err(AttemptError::Cancelled) => return Err(CoreError::Cancelled),
                    Err(err) => {
                        let retryable = err.is_retryable();
                        any_retryable |= retryable;
                        let reason = err.summary();
                        let will_retry = idx + 1 < candidates.len()
                            || (round < self.config.max_retries && any_retryable);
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
                        last_url = candidate_url.clone();
                        last_error = Some(err);
                    }
                }
            }

            if !any_retryable || round == self.config.max_retries {
                break;
            }

            let delay =
                backoff_duration(self.config.initial_backoff, self.config.max_backoff, round);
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

        Err(match last_error {
            Some(err) => err.into_core_error(last_url, task.destination.clone()),
            None => CoreError::DownloadFailed {
                url: last_url,
                path: task.destination.clone(),
                detail: "download failed without diagnostic error".to_owned(),
            },
        })
    }

    /// 针对单个候选 URL 发起 HTTP 请求、流式写入 `.part`、校验摘要并原子替换目标文件。
    async fn attempt_single_url(
        &self,
        task: &DownloadTask,
        url: &str,
        cancel: &CancellationToken,
        progress: Option<&ProgressCallback>,
    ) -> std::result::Result<DownloadOutcome, AttemptError> {
        let response = tokio::select! {
            biased;
            () = cancel.cancelled() => return Err(AttemptError::Cancelled),
            res = self.client.get(url).send() => {
                res.map_err(|err| AttemptError::Transport(err.to_string()))?
            }
        };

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
        let (bytes, actual_hash) = match stream_response_to_part(
            task,
            response,
            &part_path,
            total_bytes,
            self.config.progress_min_interval,
            cancel,
            progress,
        )
        .await
        {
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
            return Err(AttemptError::Io {
                path: task.destination.clone(),
                source,
            });
        }

        emit_progress(
            progress,
            DownloadProgressEvent::Completed {
                destination: task.destination.clone(),
                bytes,
                source_url: url.to_owned(),
            },
        );
        Ok(DownloadOutcome {
            destination: task.destination.clone(),
            bytes,
            skipped: false,
            source_url: Some(url.to_owned()),
        })
    }
}

//! 多源并发原子下载器（支持流式 SHA1/SHA256 校验、镜像回退、指数退避与取消清理）。

mod attempt;
pub mod progress;
pub mod types;

use std::path::PathBuf;
use std::sync::Arc;

use tokio::sync::Semaphore;
use tokio::task::JoinSet;
use tokio_util::sync::CancellationToken;

use crate::error::{CoreError, Result};
use crate::net::downloader::attempt::download_with_fallback;
use crate::net::downloader::progress::emit_progress;
pub use crate::net::downloader::progress::{
    DEFAULT_PROGRESS_INTERVAL, DownloadProgressEvent, ProgressCallback,
};
use crate::net::downloader::types::io_err;
pub use crate::net::downloader::types::{
    DEFAULT_INITIAL_BACKOFF, DEFAULT_MAX_BACKOFF, DEFAULT_MAX_CONCURRENCY, DEFAULT_MAX_RETRIES,
    DownloadOutcome, DownloadTask, DownloaderConfig, part_file_path,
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

        download_with_fallback(
            &self.client,
            &self.config,
            task,
            &candidates,
            cancel,
            progress.as_ref(),
        )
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
}

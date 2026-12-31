//! 多源并发原子下载调度引擎。

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use tokio::sync::Semaphore;
use tokio::task::JoinSet;
use tokio_util::sync::CancellationToken;

use crate::error::{CoreError, Result};
use crate::net::downloader::attempt::{FallbackDownloadContext, download_with_fallback};
use crate::net::downloader::progress::{DownloadProgressEvent, ProgressCallback, emit_progress};
use crate::net::downloader::types::{DownloadOutcome, DownloadTask, DownloaderConfig};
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
                .map_err(|source| CoreError::io(&task.destination, source))?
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
            FallbackDownloadContext {
                client: &self.client,
                mirror: self.mirror.as_ref(),
                config: &self.config,
                cancel,
                progress: progress.as_ref(),
            },
            task,
            &candidates,
        )
        .await
    }

    /// 并发下载一批文件，按 `max_concurrency` 限流并按输入顺序返回结果。
    ///
    /// 对规范化后指向同一目标路径的任务自动去重并校验摘要/大小兼容性；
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
        let DeduplicatedBatch {
            tasks: unique_tasks,
            groups: mut unique_groups,
        } = deduplicate_tasks(tasks)?;
        let semaphore = Arc::new(Semaphore::new(self.config.max_concurrency));
        let batch_cancel = cancel.child_token();
        let mut join_set = JoinSet::new();

        for (unique_idx, task) in unique_tasks.into_iter().enumerate() {
            let downloader = self.clone();
            let permit_pool = Arc::clone(&semaphore);
            let task_cancel = batch_cancel.clone();
            let task_progress = progress.as_ref().map(Arc::clone);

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
                Ok::<(usize, DownloadOutcome), CoreError>((unique_idx, outcome))
            });
        }

        let mut results: Vec<Option<DownloadOutcome>> = vec![None; total];
        let mut first_error: Option<CoreError> = None;

        while let Some(joined) = join_set.join_next().await {
            match joined {
                Ok(Ok((unique_idx, mut outcome))) => {
                    if let Some(group) = unique_groups.get_mut(unique_idx) {
                        let last_pos = group.len().saturating_sub(1);
                        for (pos, (orig_idx, orig_dest)) in group.drain(..).enumerate() {
                            if let Some(slot) = results.get_mut(orig_idx) {
                                let is_last = pos == last_pos;
                                let destination = match orig_dest {
                                    Some(dest) => dest,
                                    None if is_last => std::mem::take(&mut outcome.destination),
                                    None => outcome.destination.clone(),
                                };
                                let source_url = if is_last {
                                    outcome.source_url.take()
                                } else {
                                    outcome.source_url.clone()
                                };
                                *slot = Some(DownloadOutcome {
                                    destination,
                                    bytes: outcome.bytes,
                                    skipped: outcome.skipped,
                                    source_url,
                                });
                            }
                        }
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

/// 批量下载去重结果：唯一任务列表与其对应的原始下标及可选覆盖目标路径分组。
struct DeduplicatedBatch {
    tasks: Vec<DownloadTask>,
    groups: Vec<Vec<(usize, Option<PathBuf>)>>,
}

/// 按规范化目标路径对批量下载任务去重，并校验重复项的大小与摘要是否兼容。
fn deduplicate_tasks(tasks: Vec<DownloadTask>) -> Result<DeduplicatedBatch> {
    let mut key_to_idx: HashMap<String, usize> = HashMap::new();
    let mut unique_tasks: Vec<DownloadTask> = Vec::new();
    let mut unique_groups: Vec<Vec<(usize, Option<PathBuf>)>> = Vec::new();

    for (orig_idx, task) in tasks.into_iter().enumerate() {
        let key = normalize_destination_key(&task.destination);

        if let Some(&existing_idx) = key_to_idx.get(&key) {
            let existing = &mut unique_tasks[existing_idx];
            if let (Some(left), Some(right)) = (existing.expected_size, task.expected_size)
                && left != right
            {
                return Err(CoreError::InvalidConfig {
                    detail: format!(
                        "conflicting expected_size for duplicate destination '{}': {left} != {right}",
                        task.destination.display()
                    ),
                });
            }
            if existing.expected_size.is_none() {
                existing.expected_size = task.expected_size;
            }

            if let (Some(left), Some(right)) = (&existing.expected_hash, &task.expected_hash)
                && (left.algorithm != right.algorithm || !left.matches(&right.hex))
            {
                return Err(CoreError::InvalidConfig {
                    detail: format!(
                        "conflicting expected_hash for duplicate destination '{}'",
                        task.destination.display()
                    ),
                });
            }
            if existing.expected_hash.is_none() {
                existing.expected_hash = task.expected_hash;
            }

            unique_groups[existing_idx].push((orig_idx, Some(task.destination)));
        } else {
            let new_idx = unique_tasks.len();
            key_to_idx.insert(key, new_idx);
            unique_tasks.push(task);
            unique_groups.push(vec![(orig_idx, None)]);
        }
    }

    Ok(DeduplicatedBatch {
        tasks: unique_tasks,
        groups: unique_groups,
    })
}

/// 生成用于去重的规范化目标路径键（Windows 下统一分隔符并忽略大小写）。
fn normalize_destination_key(path: &Path) -> String {
    let raw = path.to_string_lossy();
    #[cfg(windows)]
    {
        raw.replace('/', "\\").to_lowercase()
    }
    #[cfg(not(windows))]
    {
        raw.into_owned()
    }
}

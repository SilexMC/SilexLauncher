//! `.mrpack` 远程文件并发下载、多源 URL 回退与 CAS 去重挂载。

use std::collections::HashSet;
use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use silex_core::CoreError;
use silex_core::net::{MirrorProvider, ResourceKind as NetResourceKind};
use tokio::sync::Semaphore;
use tokio::task::JoinSet;
use tokio_util::sync::CancellationToken;

use crate::error::{ContentError, Result};
use crate::modpack::archive::validate_mrpack_entry_path;
use crate::modpack::import::MrpackImportProgress;
use crate::modpack::model::{MrpackEnvSupport, MrpackFile};
use crate::modrinth::{ExpectedDownload, download_url_to_temp_verified};
use crate::store::{ResourceKind, ResourceManager, remove_file_forcing_writable};

/// 临时下载目录名（位于 `resources/blobs/.tmp` 下）。
const TEMP_SUBDIR: &str = ".tmp";

/// 整合包单文件重试退避策略。
#[derive(Debug, Clone, Copy)]
pub(super) struct PackRetryPolicy {
    pub(super) max_retries: usize,
    pub(super) initial_backoff: Duration,
    pub(super) max_backoff: Duration,
}

/// 整合包远程文件并发下载上下文。
pub(super) struct PackDownloadContext<'a> {
    pub(super) files: Vec<MrpackFile>,
    pub(super) instance_id: &'a str,
    pub(super) instance_dir: &'a Path,
    pub(super) resources: &'a ResourceManager,
    pub(super) http_client: &'a reqwest::Client,
    pub(super) mirror: Option<Arc<dyn MirrorProvider>>,
    pub(super) retry: PackRetryPolicy,
    pub(super) max_concurrency: usize,
    pub(super) cancel: &'a CancellationToken,
}

/// 并发工作任务共享的只读下载上下文，避免每个文件重复分配实例 ID 与路径。
struct DownloadShared {
    resources: ResourceManager,
    http_client: reqwest::Client,
    mirror: Option<Arc<dyn MirrorProvider>>,
    retry: PackRetryPolicy,
    instance_id: String,
    instance_dir: PathBuf,
    semaphore: Arc<Semaphore>,
}

/// 并发处理 `modrinth.index.json` 中的全部远程文件。
pub(super) async fn download_pack_files<F>(
    ctx: PackDownloadContext<'_>,
    on_progress: &F,
) -> Result<(usize, usize, usize)>
where
    F: Fn(MrpackImportProgress) + Send + Sync,
{
    let mut skipped_server_only = 0usize;
    let mut work_items = Vec::with_capacity(ctx.files.len());
    for file in ctx.files {
        let unsupported_client = file
            .env
            .as_ref()
            .is_some_and(|env| env.client == MrpackEnvSupport::Unsupported);
        if unsupported_client {
            skipped_server_only += 1;
            continue;
        }
        work_items.push(file);
    }

    let total_bytes = work_items
        .iter()
        .fold(0u64, |acc, item| acc.saturating_add(item.file_size));
    on_progress(MrpackImportProgress::DownloadingFiles {
        total_files: work_items.len(),
        total_bytes,
    });

    let shared = Arc::new(DownloadShared {
        resources: ctx.resources.clone(),
        http_client: ctx.http_client.clone(),
        mirror: ctx.mirror,
        retry: ctx.retry,
        instance_id: ctx.instance_id.to_owned(),
        instance_dir: ctx.instance_dir.to_path_buf(),
        semaphore: Arc::new(Semaphore::new(ctx.max_concurrency)),
    });
    let batch_cancel = ctx.cancel.child_token();
    let mut join_set = JoinSet::new();

    for item in work_items {
        let shared = Arc::clone(&shared);
        let task_cancel = batch_cancel.clone();
        let file_size = item.file_size;

        join_set.spawn(async move {
            let _permit = tokio::select! {
                biased;
                () = task_cancel.cancelled() => return Err(ContentError::Core(CoreError::Cancelled)),
                acq = Arc::clone(&shared.semaphore).acquire_owned() => acq.map_err(|_| ContentError::Core(CoreError::Cancelled))?,
            };
            let is_dedup = process_single_pack_file(&item, &shared, &task_cancel).await?;
            Ok((is_dedup, file_size))
        });
    }

    let mut downloaded = 0usize;
    let mut deduplicated = 0usize;
    let mut first_err: Option<ContentError> = None;

    while let Some(joined) = join_set.join_next().await {
        match joined {
            Ok(Ok((is_dedup, bytes))) => {
                if is_dedup {
                    deduplicated += 1;
                } else {
                    downloaded += 1;
                }
                on_progress(MrpackImportProgress::FileCompleted {
                    bytes,
                    deduplicated: is_dedup,
                });
            }
            Ok(Err(err)) => {
                if first_err.is_none() {
                    first_err = Some(err);
                    batch_cancel.cancel();
                }
            }
            Err(join_err) => {
                if first_err.is_none() {
                    first_err = Some(ContentError::Modpack {
                        detail: format!("mrpack download worker failed: {join_err}"),
                    });
                    batch_cancel.cancel();
                }
            }
        }
    }

    if let Some(err) = first_err {
        return Err(err);
    }
    Ok((downloaded, deduplicated, skipped_server_only))
}

/// 处理单个整合包远程条目：受管资源走 CAS+硬链接，其他路径走实例独占原子落盘。
async fn process_single_pack_file(
    item: &MrpackFile,
    shared: &DownloadShared,
    cancel: &CancellationToken,
) -> Result<bool> {
    let instance_id = shared.instance_id.as_str();
    let instance_dir = shared.instance_dir.as_path();
    let resources = &shared.resources;
    let rel_path = validate_mrpack_entry_path(&item.path)?;
    let managed_kind = classify_managed_resource_kind(&rel_path);
    let sha512 = item.hashes.sha512.trim().to_ascii_lowercase();
    let sha1 = item.hashes.sha1.trim().to_ascii_lowercase();

    if let Some(kind) = managed_kind
        && !sha512.is_empty()
    {
        let resources_clone = resources.clone();
        let instance_id_owned = instance_id.to_owned();
        let rel_path_owned = rel_path.clone();
        let sha512_query = sha512.clone();
        let linked_existing = tokio::task::spawn_blocking(move || -> Result<bool> {
            if let Some(existing) = resources_clone.index().get_blob_by_sha512(&sha512_query)?
                && resources_clone.blobs().contains(&existing.hashes.sha256)?
            {
                resources_clone.link_blob_to_relative_path(
                    &instance_id_owned,
                    &existing.hashes.sha256,
                    &rel_path_owned,
                    kind,
                )?;
                return Ok(true);
            }
            Ok(false)
        })
        .await
        .map_err(|err| ContentError::Modpack {
            detail: format!("blocking dedup link task failed: {err}"),
        })??;
        if linked_existing {
            return Ok(true);
        }
    }

    let temp_dir = resources.blobs().blobs_dir().join(TEMP_SUBDIR);
    let expected = ExpectedDownload {
        sha512: (!sha512.is_empty()).then_some(sha512.as_str()),
        sha1: (!sha1.is_empty()).then_some(sha1.as_str()),
        size: (item.file_size > 0).then_some(item.file_size),
    };
    let temp_path =
        download_with_url_fallback(shared, &item.downloads, &temp_dir, expected, cancel).await?;

    if let Some(kind) = managed_kind {
        let resources_clone = resources.clone();
        let instance_id_owned = instance_id.to_owned();
        tokio::task::spawn_blocking(move || -> Result<bool> {
            let stored_res = resources_clone.blobs().put_file(&temp_path);
            drop(remove_file_forcing_writable(&temp_path));
            let stored = stored_res?;
            resources_clone.register_stored_blob(
                &stored,
                Path::new(&rel_path),
                Some(kind),
                None,
            )?;
            resources_clone.link_blob_to_relative_path(
                &instance_id_owned,
                &stored.hashes.sha256,
                &rel_path,
                kind,
            )?;
            Ok(stored.deduplicated)
        })
        .await
        .map_err(|err| ContentError::Modpack {
            detail: format!("blocking blob ingest task failed: {err}"),
        })?
    } else {
        let dest_path = instance_dir.join(&rel_path);
        tokio::task::spawn_blocking(move || -> Result<bool> {
            let copy_res = copy_to_exclusive_file(&temp_path, &dest_path);
            drop(remove_file_forcing_writable(&temp_path));
            copy_res?;
            Ok(false)
        })
        .await
        .map_err(|err| ContentError::Modpack {
            detail: format!("blocking exclusive file copy task failed: {err}"),
        })?
    }
}

/// 按镜像路由展开候选 URL 列表，顺序尝试下载并对瞬态网络故障执行指数退避重试。
async fn download_with_url_fallback(
    shared: &DownloadShared,
    urls: &[String],
    temp_dir: &Path,
    expected: ExpectedDownload<'_>,
    cancel: &CancellationToken,
) -> Result<PathBuf> {
    if urls.is_empty() {
        return Err(ContentError::Modpack {
            detail: "mrpack file entry has no download urls".to_owned(),
        });
    }
    let mirror = shared.mirror.as_deref();
    let mut last_err: Option<ContentError> = None;

    for attempt in 0..=shared.retry.max_retries {
        if attempt > 0 {
            let factor = 1u32 << (attempt - 1).min(16);
            let delay = shared
                .retry
                .initial_backoff
                .saturating_mul(factor)
                .min(shared.retry.max_backoff);
            tokio::select! {
                biased;
                () = cancel.cancelled() => return Err(ContentError::Core(CoreError::Cancelled)),
                () = tokio::time::sleep(delay) => {}
            }
        }

        let candidates = resolve_pack_candidates(urls, mirror);
        let mut saw_retryable = false;

        for candidate in &candidates {
            let started = Instant::now();
            match download_url_to_temp_verified(
                &shared.http_client,
                candidate,
                temp_dir,
                expected,
                cancel,
            )
            .await
            {
                Ok(path) => {
                    if let Some(m) = mirror {
                        m.report_success(candidate, started.elapsed());
                    }
                    return Ok(path);
                }
                Err(err) if err.is_cancelled() => return Err(err),
                Err(err) => {
                    if let Some(m) = mirror {
                        let is_rate_limited = matches!(
                            err,
                            ContentError::ModrinthApi {
                                status: Some(429),
                                ..
                            }
                        );
                        m.report_failure(candidate, is_rate_limited);
                    }
                    if is_retryable_pack_error(&err) {
                        saw_retryable = true;
                    }
                    last_err = Some(err);
                }
            }
        }

        if !saw_retryable {
            break;
        }
    }

    Err(last_err.unwrap_or_else(|| ContentError::Modpack {
        detail: "all mrpack download urls failed".to_owned(),
    }))
}

/// 经由 `MirrorProvider` 展开并去重整合包远程文件的全部候选下载 URL。
fn resolve_pack_candidates(urls: &[String], mirror: Option<&dyn MirrorProvider>) -> Vec<String> {
    let mut out = Vec::with_capacity(urls.len());
    let mut seen = HashSet::with_capacity(urls.len());
    for raw in urls {
        let resolved = mirror
            .and_then(|m| {
                m.resolve_candidates(NetResourceKind::CommunityCdn, raw)
                    .ok()
            })
            .filter(|list| !list.is_empty())
            .unwrap_or_else(|| vec![raw.clone()]);
        for candidate in resolved {
            if seen.insert(candidate.clone()) {
                out.push(candidate);
            }
        }
    }
    out
}

/// 判断整合包下载错误是否属于网络断流、超时、限流或服务端瞬态故障。
fn is_retryable_pack_error(err: &ContentError) -> bool {
    matches!(
        err,
        ContentError::ModrinthApi { status: None, .. }
            | ContentError::ModrinthApi {
                status: Some(408 | 429 | 500..=599),
                ..
            }
    )
}

/// 根据相对路径判断是否为全局资源库受管资源类型。
fn classify_managed_resource_kind(rel_path: &str) -> Option<ResourceKind> {
    if rel_path.starts_with("mods/") {
        Some(ResourceKind::Mod)
    } else if rel_path.starts_with("resourcepacks/") {
        Some(ResourceKind::ResourcePack)
    } else if rel_path.starts_with("shaderpacks/") {
        Some(ResourceKind::ShaderPack)
    } else if rel_path.starts_with("saves/") && rel_path.contains("/datapacks/") {
        Some(ResourceKind::DataPack)
    } else {
        None
    }
}

/// 将临时文件复制为实例独占普通文件（用于非受管资源路径）。
fn copy_to_exclusive_file(src: &Path, dest: &Path) -> Result<()> {
    if let Some(parent) = dest.parent() {
        fs::create_dir_all(parent).map_err(|source| ContentError::Io {
            path: parent.to_path_buf(),
            source,
        })?;
    }
    let mut reader = File::open(src).map_err(|source| ContentError::Io {
        path: src.to_path_buf(),
        source,
    })?;
    let mut writer = File::create(dest).map_err(|source| ContentError::Io {
        path: dest.to_path_buf(),
        source,
    })?;
    io::copy(&mut reader, &mut writer).map_err(|source| ContentError::Io {
        path: dest.to_path_buf(),
        source,
    })?;
    io::Write::flush(&mut writer).map_err(|source| ContentError::Io {
        path: dest.to_path_buf(),
        source,
    })?;
    Ok(())
}

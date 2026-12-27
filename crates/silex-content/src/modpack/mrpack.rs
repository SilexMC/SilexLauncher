//! `.mrpack` 整合包全自动导入编排器（实例创建 -> 原版/Loader -> 并发入库硬链接 -> 安全解压）。

use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use silex_core::CoreError;
use silex_core::instance::{CreateInstanceRequest, LoaderKind};
use tokio::sync::Semaphore;
use tokio::task::JoinSet;
use tokio_util::sync::CancellationToken;

use crate::error::{ContentError, Result};
use crate::modpack::extract::{extract_overrides, read_mrpack_index, validate_mrpack_entry_path};
use crate::modpack::loader::install_game_and_loader;
use crate::modpack::model::{
    MrpackEnvSupport, MrpackFile, MrpackImportOptions, MrpackImportReport,
};
use crate::modrinth::installer::{ExpectedDownload, download_url_to_temp_verified};
use crate::store::link::remove_file_forcing_writable;
use crate::store::manager::ResourceManager;
use crate::store::model::ResourceKind;

/// 临时下载目录名（位于 `resources/blobs/.tmp` 下）。
const TEMP_SUBDIR: &str = ".tmp";

/// `.mrpack` 整合包导入实时进度事件。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MrpackImportProgress {
    /// 正在安装整合包指定的 Minecraft 原版与模组加载器。
    InstallingGameAndLoader {
        /// Minecraft 游戏版本号。
        mc_version: String,
    },
    /// 已规划整合包远程文件列表，准备并发下载。
    DownloadingFiles {
        /// 客户端需要处理的远程文件总数。
        total_files: usize,
        /// 客户端需要处理的远程文件总字节数。
        total_bytes: u64,
    },
    /// 单个整合包远程文件已完成下载或去重挂载。
    FileCompleted {
        /// 文件字节数。
        bytes: u64,
        /// 是否命中本地全局库去重。
        deduplicated: bool,
    },
    /// 正在解压整合包 `overrides` 覆盖目录并同步资源索引。
    ExtractingOverrides,
}

/// 导入标准 `.mrpack` 整合包为方案 A 独立实例。
pub async fn import_mrpack(
    mrpack_path: &Path,
    resources: &ResourceManager,
    http_client: &reqwest::Client,
    options: &MrpackImportOptions,
    cancel: CancellationToken,
) -> Result<MrpackImportReport> {
    import_mrpack_with_progress(mrpack_path, resources, http_client, options, cancel, |_| {}).await
}

/// 导入标准 `.mrpack` 整合包为方案 A 独立实例，并通过回调实时上报导入进度。
pub async fn import_mrpack_with_progress<F>(
    mrpack_path: &Path,
    resources: &ResourceManager,
    http_client: &reqwest::Client,
    options: &MrpackImportOptions,
    cancel: CancellationToken,
    on_progress: F,
) -> Result<MrpackImportReport>
where
    F: Fn(MrpackImportProgress) + Send + Sync,
{
    if cancel.is_cancelled() {
        return Err(ContentError::Core(CoreError::Cancelled));
    }
    let (index, deps) = read_mrpack_index(mrpack_path)?;

    let inst_name = options
        .instance_name
        .clone()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| index.name.clone());
    let mut create_req = CreateInstanceRequest::new(inst_name, deps.mc_version.clone())
        .with_loader(deps.loader.clone());
    create_req.custom_id = options.custom_id.clone();
    let mut instance = resources.instances().create(create_req)?;

    let (installed_game, installed_loader) = if options.install_game_and_loader {
        on_progress(MrpackImportProgress::InstallingGameAndLoader {
            mc_version: deps.mc_version.clone(),
        });
        install_game_and_loader(
            resources,
            http_client,
            &instance.manifest.id,
            &deps.mc_version,
            &deps.loader,
            options,
            &cancel,
        )
        .await?;
        instance = resources.instances().get(&instance.manifest.id)?;
        (true, deps.loader.kind != LoaderKind::Vanilla)
    } else {
        (false, false)
    };

    let (downloaded_files, deduplicated_files, skipped_server_only_files) = download_pack_files(
        &index.files,
        &instance.manifest.id,
        &instance.instance_dir,
        resources,
        http_client,
        options.max_concurrency.max(1),
        &cancel,
        &on_progress,
    )
    .await?;

    on_progress(MrpackImportProgress::ExtractingOverrides);
    let extracted_override_files = extract_overrides(
        mrpack_path,
        &instance.instance_dir,
        options.max_override_bytes,
    )?;

    // 将 overrides 中的本地模组/资源包/光影包自动纳管进全局仓库并硬链接去重
    let _ = resources.sync_instance(&instance.manifest.id)?;
    let final_instance = resources.instances().get(&instance.manifest.id)?;

    Ok(MrpackImportReport {
        instance: final_instance,
        pack_name: index.name,
        pack_version: index.version_id,
        mc_version: deps.mc_version,
        loader: deps.loader,
        downloaded_files,
        deduplicated_files,
        skipped_server_only_files,
        extracted_override_files,
        installed_game,
        installed_loader,
    })
}

/// 并发处理 `modrinth.index.json` 中的全部远程文件。
#[allow(clippy::too_many_arguments)]
async fn download_pack_files<F>(
    files: &[MrpackFile],
    instance_id: &str,
    instance_dir: &Path,
    resources: &ResourceManager,
    http_client: &reqwest::Client,
    max_concurrency: usize,
    cancel: &CancellationToken,
    on_progress: &F,
) -> Result<(usize, usize, usize)>
where
    F: Fn(MrpackImportProgress) + Send + Sync,
{
    let mut skipped_server_only = 0usize;
    let mut work_items = Vec::new();
    for file in files {
        let unsupported_client = file
            .env
            .as_ref()
            .is_some_and(|env| env.client == MrpackEnvSupport::Unsupported);
        if unsupported_client {
            skipped_server_only += 1;
            continue;
        }
        work_items.push(file.clone());
    }

    let total_bytes = work_items
        .iter()
        .fold(0u64, |acc, item| acc.saturating_add(item.file_size));
    on_progress(MrpackImportProgress::DownloadingFiles {
        total_files: work_items.len(),
        total_bytes,
    });

    let semaphore = Arc::new(Semaphore::new(max_concurrency));
    let batch_cancel = cancel.child_token();
    let mut join_set = JoinSet::new();

    for item in work_items {
        let permit_pool = Arc::clone(&semaphore);
        let task_cancel = batch_cancel.clone();
        let res_mgr = resources.clone();
        let client = http_client.clone();
        let inst_id = instance_id.to_owned();
        let inst_dir = instance_dir.to_path_buf();
        let file_size = item.file_size;

        join_set.spawn(async move {
            let _permit = tokio::select! {
                biased;
                () = task_cancel.cancelled() => return Err(ContentError::Core(CoreError::Cancelled)),
                acq = permit_pool.acquire_owned() => acq.map_err(|_| ContentError::Core(CoreError::Cancelled))?,
            };
            let is_dedup = process_single_pack_file(
                &item,
                &inst_id,
                &inst_dir,
                &res_mgr,
                &client,
                &task_cancel,
            )
            .await?;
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
    instance_id: &str,
    instance_dir: &Path,
    resources: &ResourceManager,
    client: &reqwest::Client,
    cancel: &CancellationToken,
) -> Result<bool> {
    let rel_path = validate_mrpack_entry_path(&item.path)?;
    let managed_kind = classify_managed_resource_kind(&rel_path);
    let sha512 = item.hashes.sha512.trim().to_ascii_lowercase();
    let sha1 = item.hashes.sha1.trim().to_ascii_lowercase();

    if let Some(kind) = managed_kind
        && !sha512.is_empty()
        && let Some(existing) = resources.index().get_blob_by_sha512(&sha512)?
        && resources.blobs().contains(&existing.hashes.sha256)?
    {
        resources.link_blob_to_relative_path(
            instance_id,
            &existing.hashes.sha256,
            &rel_path,
            kind,
        )?;
        return Ok(true);
    }

    let temp_dir = resources.blobs().blobs_dir().join(TEMP_SUBDIR);
    let temp_path = download_with_url_fallback(
        client,
        &item.downloads,
        &temp_dir,
        &sha512,
        &sha1,
        item.file_size,
        cancel,
    )
    .await?;

    if let Some(kind) = managed_kind {
        let stored_res = resources.blobs().put_file(&temp_path);
        let _ = remove_file_forcing_writable(&temp_path);
        let stored = stored_res?;
        resources.register_stored_blob(&stored, Path::new(&rel_path), Some(kind), None)?;
        resources.link_blob_to_relative_path(
            instance_id,
            &stored.hashes.sha256,
            &rel_path,
            kind,
        )?;
        Ok(stored.deduplicated)
    } else {
        let dest_path = instance_dir.join(&rel_path);
        let copy_res = copy_to_exclusive_file(&temp_path, &dest_path);
        let _ = remove_file_forcing_writable(&temp_path);
        copy_res?;
        Ok(false)
    }
}

async fn download_with_url_fallback(
    client: &reqwest::Client,
    urls: &[String],
    temp_dir: &Path,
    sha512: &str,
    sha1: &str,
    file_size: u64,
    cancel: &CancellationToken,
) -> Result<PathBuf> {
    if urls.is_empty() {
        return Err(ContentError::Modpack {
            detail: "mrpack file entry has no download urls".to_owned(),
        });
    }
    let expected = ExpectedDownload {
        sha512: (!sha512.is_empty()).then_some(sha512),
        sha1: (!sha1.is_empty()).then_some(sha1),
        size: (file_size > 0).then_some(file_size),
    };
    let mut last_err: Option<ContentError> = None;
    for url in urls {
        match download_url_to_temp_verified(client, url, temp_dir, expected, cancel).await {
            Ok(path) => return Ok(path),
            Err(err) if err.is_cancelled() => return Err(err),
            Err(err) => last_err = Some(err),
        }
    }
    Err(last_err.unwrap_or_else(|| ContentError::Modpack {
        detail: "all mrpack download urls failed".to_owned(),
    }))
}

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

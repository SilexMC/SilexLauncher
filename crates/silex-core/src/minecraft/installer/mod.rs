//! Minecraft 原版完整下载安装编排器。
//!
//! 串联版本总清单、单版本元数据 `<version>.json`、客户端本体 `client.jar`、
//! 平台依赖库/natives 与资源索引 `assets/objects`，通过 [`Downloader`] 并发落盘与校验。

pub mod types;

use std::path::{Path, PathBuf};
use std::sync::Arc;

use tokio_util::sync::CancellationToken;

pub use types::{InstallEvent, InstallOptions, InstallProgressCallback, InstallReport};

use crate::error::{CoreError, Result};
use crate::minecraft::assets::{AssetIndex, build_asset_index_download_task};
use crate::minecraft::libraries::{extract_library_download_tasks, resolve_libraries};
use crate::minecraft::manifest::{
    VersionEntry, VersionManifest, fetch_version_manifest_from_url,
    fetch_version_manifest_with_cache,
};
use crate::minecraft::version::VersionMetadata;
use crate::net::{
    DownloadOutcome, DownloadProgressEvent, DownloadTask, Downloader, DownloaderConfig,
    ExpectedHash, MirrorProvider, ProgressCallback, ResourceKind,
};

/// Minecraft 原版完整下载安装编排器。
#[derive(Clone)]
pub struct VanillaInstaller {
    client: reqwest::Client,
    mirror: Arc<dyn MirrorProvider>,
    downloader: Downloader,
}

impl VanillaInstaller {
    /// 使用共享 HTTP 客户端、镜像源路由器与下载器配置构造安装器。
    pub fn new(
        client: reqwest::Client,
        mirror: Arc<dyn MirrorProvider>,
        downloader_config: DownloaderConfig,
    ) -> Result<Self> {
        let downloader = Downloader::new(client.clone(), Arc::clone(&mirror), downloader_config)?;
        Ok(Self {
            client,
            mirror,
            downloader,
        })
    }

    /// 拉取版本总清单（若配置了缓存路径则自动刷新或离线回退）。
    pub async fn fetch_manifest(&self, options: &InstallOptions) -> Result<VersionManifest> {
        match &options.manifest_cache_path {
            Some(cache_path) => {
                fetch_version_manifest_with_cache(
                    &self.client,
                    self.mirror.as_ref(),
                    &options.manifest_url,
                    cache_path,
                )
                .await
            }
            None => {
                fetch_version_manifest_from_url(
                    &self.client,
                    self.mirror.as_ref(),
                    &options.manifest_url,
                )
                .await
            }
        }
    }

    /// 下载并安装指定版本 ID 的全部原版文件（清单 -> 元数据 -> 客户端本体 + 依赖库 + 资源对象）。
    pub async fn install_version(
        &self,
        version_id: &str,
        options: &InstallOptions,
        cancel: CancellationToken,
        progress: Option<InstallProgressCallback>,
    ) -> Result<InstallReport> {
        validate_version_id(version_id)?;
        if cancel.is_cancelled() {
            return Err(CoreError::Cancelled);
        }

        emit_install_event(progress.as_ref(), InstallEvent::FetchingManifest);
        let manifest = self.fetch_manifest(options).await?;
        let entry =
            manifest
                .find_version(version_id)
                .ok_or_else(|| CoreError::InvalidMetadata {
                    detail: format!("version '{version_id}' not found in version manifest"),
                })?;

        let download_cb = wrap_download_progress(progress.as_ref());
        let (version_json_path, metadata) = self
            .download_and_parse_version_metadata(
                entry,
                &options.minecraft_dir,
                cancel.clone(),
                progress.as_ref(),
                download_cb.clone(),
            )
            .await?;

        let (tasks, meta) = self
            .collect_install_tasks(
                version_id,
                &metadata,
                options,
                cancel.clone(),
                progress.as_ref(),
                download_cb.clone(),
            )
            .await?;

        let total_files = tasks.len();
        emit_install_event(
            progress.as_ref(),
            InstallEvent::DownloadingFiles { total_files },
        );

        let outcomes = self
            .downloader
            .download_batch(tasks, cancel, download_cb)
            .await?;

        let report =
            build_install_report(version_id.to_owned(), version_json_path, meta, &outcomes);
        emit_install_event(
            progress.as_ref(),
            InstallEvent::Completed {
                total_files: report.total_files,
                downloaded_files: report.downloaded_files,
                skipped_files: report.skipped_files,
            },
        );
        Ok(report)
    }

    /// 下载目标版本的 `<version>.json` 并解析为 [`VersionMetadata`]。
    async fn download_and_parse_version_metadata(
        &self,
        entry: &VersionEntry,
        minecraft_dir: &Path,
        cancel: CancellationToken,
        progress: Option<&InstallProgressCallback>,
        download_cb: Option<ProgressCallback>,
    ) -> Result<(PathBuf, VersionMetadata)> {
        emit_install_event(
            progress,
            InstallEvent::DownloadingVersionMetadata {
                version_id: entry.id.clone(),
            },
        );

        let version_json_path = minecraft_dir
            .join("versions")
            .join(&entry.id)
            .join(format!("{}.json", entry.id));

        let mut task = DownloadTask::new(
            ResourceKind::VersionMetadata,
            entry.url.clone(),
            version_json_path.clone(),
        );
        if let Some(sha1) = entry.sha1.as_deref().filter(|s| !s.is_empty()) {
            task = task.with_hash(ExpectedHash::sha1(sha1));
        }

        self.downloader
            .download_file(&task, cancel, download_cb)
            .await?;
        let metadata = VersionMetadata::load_from_file(&version_json_path)?;
        Ok((version_json_path, metadata))
    }

    /// 汇总客户端本体、依赖库/natives 与资源索引/对象的全部下载任务。
    async fn collect_install_tasks(
        &self,
        version_id: &str,
        metadata: &VersionMetadata,
        options: &InstallOptions,
        cancel: CancellationToken,
        progress: Option<&InstallProgressCallback>,
        download_cb: Option<ProgressCallback>,
    ) -> Result<(Vec<DownloadTask>, PreparedInstallMeta)> {
        let mut tasks = Vec::new();
        let mut client_jar_path = None;

        // 始终使用经 validate_version_id 校验的 version_id 构造落盘路径，避免远程 metadata.id 注入路径穿越。
        if let Some(client_artifact) = metadata.downloads.as_ref().and_then(|d| d.client.as_ref())
            && let Some(url) = client_artifact.url.as_deref().filter(|u| !u.is_empty())
        {
            let jar_path = options
                .minecraft_dir
                .join("versions")
                .join(version_id)
                .join(format!("{version_id}.jar"));
            let mut task =
                DownloadTask::new(ResourceKind::ClientData, url.to_owned(), jar_path.clone());
            if let Some(size) = client_artifact.size {
                task = task.with_size(size);
            }
            if let Some(sha1) = client_artifact.sha1.as_deref().filter(|s| !s.is_empty()) {
                task = task.with_hash(ExpectedHash::sha1(sha1));
            }
            client_jar_path = Some(jar_path);
            tasks.push(task);
        }

        let libraries_root = options.minecraft_dir.join("libraries");
        let resolved_libs =
            resolve_libraries(&metadata.libraries, &options.rule_context, &libraries_root)?;
        tasks.extend(extract_library_download_tasks(&resolved_libs));

        let mut asset_index_id = None;
        let mut is_virtual_assets = false;
        let mut map_to_resources = false;

        if let Some(index_info) = &metadata.asset_index {
            emit_install_event(
                progress,
                InstallEvent::DownloadingAssetIndex {
                    index_id: index_info.id.clone(),
                },
            );
            let assets_root = options.minecraft_dir.join("assets");
            let index_task = build_asset_index_download_task(index_info, &assets_root)?;
            let index_path = index_task.destination.clone();
            self.downloader
                .download_file(&index_task, cancel, download_cb)
                .await?;

            let asset_index = AssetIndex::load_from_file(&index_path)?;
            asset_index_id = Some(index_info.id.clone());
            is_virtual_assets = asset_index.is_virtual;
            map_to_resources = asset_index.map_to_resources;
            tasks.extend(asset_index.build_download_tasks(&assets_root)?);
        }

        Ok((
            tasks,
            PreparedInstallMeta {
                client_jar_path,
                asset_index_id,
                is_virtual_assets,
                map_to_resources,
            },
        ))
    }
}

/// 内部聚合结构：待执行的安装元数据摘录。
struct PreparedInstallMeta {
    client_jar_path: Option<PathBuf>,
    asset_index_id: Option<String>,
    is_virtual_assets: bool,
    map_to_resources: bool,
}

/// 校验版本 ID 不含路径穿越、盘符冒号或控制字符。
fn validate_version_id(version_id: &str) -> Result<()> {
    let trimmed = version_id.trim();
    if trimmed.is_empty()
        || trimmed != version_id
        || trimmed == "."
        || trimmed == ".."
        || trimmed.contains('/')
        || trimmed.contains('\\')
        || trimmed.contains("..")
        || trimmed.contains(':')
        || trimmed.contains('\0')
    {
        return Err(CoreError::InvalidMetadata {
            detail: format!("unsafe minecraft version id '{version_id}'"),
        });
    }
    Ok(())
}

/// 汇总批量下载结果生成 [`InstallReport`]。
fn build_install_report(
    version_id: String,
    version_json_path: PathBuf,
    prepared: PreparedInstallMeta,
    outcomes: &[DownloadOutcome],
) -> InstallReport {
    let mut downloaded_files = 0usize;
    let mut skipped_files = 0usize;
    let mut downloaded_bytes = 0u64;
    let mut skipped_bytes = 0u64;

    for outcome in outcomes {
        if outcome.skipped {
            skipped_files += 1;
            skipped_bytes = skipped_bytes.saturating_add(outcome.bytes);
        } else {
            downloaded_files += 1;
            downloaded_bytes = downloaded_bytes.saturating_add(outcome.bytes);
        }
    }

    InstallReport {
        version_id,
        version_json_path,
        client_jar_path: prepared.client_jar_path,
        total_files: outcomes.len(),
        downloaded_files,
        skipped_files,
        downloaded_bytes,
        skipped_bytes,
        asset_index_id: prepared.asset_index_id,
        is_virtual_assets: prepared.is_virtual_assets,
        map_to_resources: prepared.map_to_resources,
    }
}

/// 安全派发安装阶段事件。
fn emit_install_event(callback: Option<&InstallProgressCallback>, event: InstallEvent) {
    if let Some(cb) = callback {
        cb(event);
    }
}

/// 将 [`InstallProgressCallback`] 适配为底层 [`ProgressCallback`]。
fn wrap_download_progress(callback: Option<&InstallProgressCallback>) -> Option<ProgressCallback> {
    callback.map(|cb| {
        let cb = Arc::clone(cb);
        Arc::new(move |event: DownloadProgressEvent| {
            cb(InstallEvent::DownloadProgress(event));
        }) as ProgressCallback
    })
}

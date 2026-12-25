//! Minecraft 原版完整下载安装编排器。
//!
//! 串联版本总清单、单版本元数据 `<version>.json`、客户端本体 `client.jar`、
//! 平台依赖库/natives 与资源索引 `assets/objects`，通过 [`Downloader`] 并发落盘与校验。

mod plan;
pub mod types;

use std::path::{Path, PathBuf};
use std::sync::Arc;

use tokio_util::sync::CancellationToken;

pub use types::{InstallEvent, InstallOptions, InstallProgressCallback, InstallReport};

use crate::error::{CoreError, Result};
use crate::game::minecraft::assets::{AssetIndex, build_asset_index_download_task};
use crate::game::minecraft::installer::plan::{
    PreparedInstallMeta, build_client_jar_task, build_install_report, build_version_metadata_task,
    emit_install_event, validate_version_id, wrap_download_progress,
};
use crate::game::minecraft::libraries::{extract_library_download_tasks, resolve_libraries};
use crate::game::minecraft::manifest::{
    VersionEntry, VersionManifest, fetch_version_manifest_from_url_with_cancel,
    fetch_version_manifest_with_cache_and_cancel,
};
use crate::game::minecraft::version::VersionMetadata;
use crate::platform::net::{
    DownloadTask, Downloader, DownloaderConfig, MirrorProvider, ProgressCallback,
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
        self.fetch_manifest_with_cancel(options, &CancellationToken::new())
            .await
    }

    /// 支持取消信号的 [`Self::fetch_manifest`] 变体。
    pub async fn fetch_manifest_with_cancel(
        &self,
        options: &InstallOptions,
        cancel: &CancellationToken,
    ) -> Result<VersionManifest> {
        match &options.manifest_cache_path {
            Some(cache_path) => {
                fetch_version_manifest_with_cache_and_cancel(
                    &self.client,
                    self.mirror.as_ref(),
                    &options.manifest_url,
                    cache_path,
                    cancel,
                )
                .await
            }
            None => {
                fetch_version_manifest_from_url_with_cancel(
                    &self.client,
                    self.mirror.as_ref(),
                    &options.manifest_url,
                    cancel,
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
        let manifest = self.fetch_manifest_with_cancel(options, &cancel).await?;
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

        let mut report =
            build_install_report(version_id.to_owned(), version_json_path, meta, &outcomes);
        if options.auto_init_instance
            && let Some(layout) = &options.storage_layout
        {
            let layout_owned = layout.clone();
            let inst_name = options
                .instance_name
                .clone()
                .unwrap_or_else(|| version_id.to_owned());
            let mut req = crate::instance::CreateInstanceRequest::new(inst_name, version_id);
            if let Some(custom_id) = &options.instance_id {
                req = req.with_custom_id(custom_id.clone());
            }
            let fallback_path = layout.instances_dir();
            let record = tokio::task::spawn_blocking(move || {
                crate::instance::InstanceManager::new(layout_owned).create(req)
            })
            .await
            .map_err(|err| join_io_err(&fallback_path, err))??;
            report.instance = Some(record);
        }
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

        let (version_json_path, task) = build_version_metadata_task(entry, minecraft_dir);
        self.downloader
            .download_file(&task, cancel, download_cb)
            .await?;
        let load_path = version_json_path.clone();
        let metadata =
            tokio::task::spawn_blocking(move || VersionMetadata::load_from_file(&load_path))
                .await
                .map_err(|err| join_io_err(&version_json_path, err))??;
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

        if let Some((jar_path, task)) =
            build_client_jar_task(version_id, metadata, &options.minecraft_dir)
        {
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

            let load_path = index_path.clone();
            let asset_index =
                tokio::task::spawn_blocking(move || AssetIndex::load_from_file(&load_path))
                    .await
                    .map_err(|err| join_io_err(&index_path, err))??;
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

/// 将阻塞任务 Join 错误映射为 [`CoreError::Io`]。
fn join_io_err(path: &Path, err: tokio::task::JoinError) -> CoreError {
    CoreError::Io {
        path: path.to_path_buf(),
        source: std::io::Error::other(format!("blocking task join error: {err}")),
    }
}

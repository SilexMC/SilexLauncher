//! `.mrpack` 整合包全自动导入编排器（实例创建 -> 原版/Loader -> 并发入库硬链接 -> 安全解压）。

use std::path::Path;

use silex_core::CoreError;
use silex_core::instance::{CreateInstanceRequest, LoaderKind};
use tokio_util::sync::CancellationToken;

use crate::error::{ContentError, Result};
use crate::modpack::archive::{extract_overrides, read_mrpack_index};
use crate::modpack::download::{PackDownloadContext, PackRetryPolicy, download_pack_files};
use crate::modpack::loader::{GameLoaderInstallRequest, install_game_and_loader};
use crate::modpack::model::{MrpackImportOptions, MrpackImportReport};
use crate::store::ResourceManager;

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
#[cfg(test)]
pub(crate) async fn import_mrpack(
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
    let mrpack_path_owned = mrpack_path.to_path_buf();
    let resources_clone = resources.clone();
    let opt_instance_name = options.instance_name.clone();
    let opt_custom_id = options.custom_id.clone();
    let (index, deps, mut instance) = tokio::task::spawn_blocking(move || {
        let (index, deps) = read_mrpack_index(&mrpack_path_owned)?;
        let inst_name = opt_instance_name
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| index.name.clone());
        let mut create_req = CreateInstanceRequest::new(inst_name, deps.mc_version.clone())
            .with_loader(deps.loader.clone());
        create_req.custom_id = opt_custom_id;
        let instance = resources_clone.instances().create(create_req)?;
        Ok::<_, ContentError>((index, deps, instance))
    })
    .await
    .map_err(|err| ContentError::Modpack {
        detail: format!("blocking mrpack index read task failed: {err}"),
    })??;

    let instance_id = instance.manifest.id.clone();
    let import_result = async {
        let (installed_game, installed_loader) = if options.install_game_and_loader {
            on_progress(MrpackImportProgress::InstallingGameAndLoader {
                mc_version: deps.mc_version.clone(),
            });
            install_game_and_loader(GameLoaderInstallRequest {
                resources,
                http_client,
                instance_id: &instance.manifest.id,
                mc_version: &deps.mc_version,
                loader: &deps.loader,
                options,
                cancel: &cancel,
            })
            .await?;
            let resources_clone = resources.clone();
            let reload_id = instance.manifest.id.clone();
            instance =
                tokio::task::spawn_blocking(move || resources_clone.instances().get(&reload_id))
                    .await
                    .map_err(|err| ContentError::Modpack {
                        detail: format!("blocking instance reload task failed: {err}"),
                    })??;
            (true, deps.loader.kind != LoaderKind::Vanilla)
        } else {
            (false, false)
        };

        let (downloaded_files, deduplicated_files, skipped_server_only_files) =
            download_pack_files(
                PackDownloadContext {
                    files: index.files,
                    instance_id: &instance.manifest.id,
                    instance_dir: &instance.instance_dir,
                    resources,
                    http_client,
                    mirror: options.mirror.clone(),
                    retry: PackRetryPolicy {
                        max_retries: options.downloader_config.max_retries,
                        initial_backoff: options.downloader_config.initial_backoff,
                        max_backoff: options.downloader_config.max_backoff,
                    },
                    max_concurrency: options.max_concurrency.max(1),
                    cancel: &cancel,
                },
                &on_progress,
            )
            .await?;

        on_progress(MrpackImportProgress::ExtractingOverrides);
        let mrpack_path_owned = mrpack_path.to_path_buf();
        let instance_dir = instance.instance_dir.clone();
        let sync_id = instance.manifest.id.clone();
        let max_override_bytes = options.max_override_bytes;
        let resources_clone = resources.clone();
        let (extracted_override_files, final_instance) = tokio::task::spawn_blocking(move || {
            let extracted_override_files =
                extract_overrides(&mrpack_path_owned, &instance_dir, max_override_bytes)?;
            // 将 overrides 中的本地模组/资源包/光影包自动纳管进全局仓库并硬链接去重
            let _ = resources_clone.sync_instance(&sync_id)?;
            let final_instance = resources_clone.instances().get(&sync_id)?;
            Ok::<_, ContentError>((extracted_override_files, final_instance))
        })
        .await
        .map_err(|err| ContentError::Modpack {
            detail: format!("blocking mrpack override extraction task failed: {err}"),
        })??;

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
    .await;

    if import_result.is_err() {
        // 导入中途失败或取消时自动回滚半成品实例，避免列表中残留缺少 overrides/config/options.txt 的同名残缺实例；
        // 已成功落盘的模组 blob 仍留在全局资源仓库中，下次重新导入时会自动去重复用。
        let cleanup_resources = resources.clone();
        let cleanup_id = instance_id.clone();
        match tokio::task::spawn_blocking(move || cleanup_resources.remove_instance(&cleanup_id))
            .await
        {
            Ok(Ok(())) => {}
            Ok(Err(cleanup_err)) => {
                tracing::warn!(
                    instance_id = %instance_id,
                    error = %cleanup_err,
                    "整合包导入失败后清理半成品实例失败"
                );
            }
            Err(join_err) => {
                tracing::warn!(
                    instance_id = %instance_id,
                    error = %join_err,
                    "整合包导入失败后清理半成品实例任务异常"
                );
            }
        }
    }

    import_result
}

//! Forge 安装器（兼容现代 1.13+ Processor 协议与经典 1.12.2 及以下 `versionInfo` 协议）。

mod legacy;
mod steps;
mod types;

use std::path::{Path, PathBuf};
use std::sync::Arc;

use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use crate::error::{CoreError, Result};
use crate::game::loader::common::{
    download_installer_libraries, ensure_parent_minecraft_jar, join_io_err,
};
use crate::game::loader::exec::TempWorkDirGuard;
use crate::game::loader::processor::{ProcessorEvent, ProcessorProgressCallback};
use crate::game::loader::{fetch_text_with_mirror, io_err, validate_safe_id};
use crate::platform::net::{
    DownloadProgressEvent, DownloadTask, Downloader, DownloaderConfig, MirrorProvider,
    ProgressCallback, ResourceKind,
};

use steps::{
    ForgeProcessorCtx, finalize_forge_metadata, run_forge_processors, unpack_forge_installer,
};

pub use types::{
    FORGE_MAVEN_BASE_URL, FORGE_METADATA_URL, ForgeInstallEvent, ForgeInstallMode,
    ForgeInstallOptions, ForgeInstallReport, ForgeProgressCallback, ForgeVersionEntry,
    build_forge_installer_url, parse_forge_version_list,
};

/// Minecraft Forge 安装器。
#[derive(Clone)]
pub struct ForgeInstaller {
    client: reqwest::Client,
    mirror: Arc<dyn MirrorProvider>,
    downloader: Downloader,
}

impl ForgeInstaller {
    /// 使用共享 HTTP 客户端、镜像源路由器与下载器配置构造 Forge 安装器。
    pub fn new(
        client: reqwest::Client,
        mirror: Arc<dyn MirrorProvider>,
        downloader_config: DownloaderConfig,
    ) -> Result<Self> {
        let downloader = Downloader::new(client.clone(), Arc::clone(&mirror), downloader_config)?;
        Ok(Self::with_downloader(client, mirror, downloader))
    }

    /// 复用外部共享 [`Downloader`] 构造 Forge 安装器。
    pub(crate) fn with_downloader(
        client: reqwest::Client,
        mirror: Arc<dyn MirrorProvider>,
        downloader: Downloader,
    ) -> Self {
        Self {
            client,
            mirror,
            downloader,
        }
    }

    /// 查询兼容指定 Minecraft 版本的 Forge 版本列表（优先 BMCLAPI，失败回退官方元数据）。
    pub async fn list_versions(
        &self,
        mc_version: &str,
        metadata_url_override: Option<&str>,
        maven_base_url: Option<&str>,
        cancel: CancellationToken,
    ) -> Result<Vec<ForgeVersionEntry>> {
        validate_safe_id("minecraft version", mc_version)?;
        let maven_base = maven_base_url
            .unwrap_or(FORGE_MAVEN_BASE_URL)
            .trim_end_matches('/');
        let url = match metadata_url_override {
            Some(override_url) => override_url.to_owned(),
            None => format!("{FORGE_METADATA_URL}#{mc_version}"),
        };

        let body = fetch_text_with_mirror(
            &self.client,
            self.mirror.as_ref(),
            ResourceKind::LoaderMetadata,
            &url,
            &cancel,
        )
        .await?;

        parse_forge_version_list(mc_version, &body, maven_base)
    }

    /// 下载 Forge 安装器并按协议版本执行现代 Processor 或经典老版解包流程。
    pub async fn install(
        &self,
        mc_version: &str,
        forge_version: &str,
        options: &ForgeInstallOptions,
        cancel: CancellationToken,
        progress: Option<ForgeProgressCallback>,
    ) -> Result<ForgeInstallReport> {
        validate_safe_id("minecraft version", mc_version)?;
        validate_safe_id("forge version", forge_version)?;
        if let Some(branch) = &options.branch {
            validate_safe_id("forge branch", branch)?;
        }
        if let Some(custom_id) = &options.custom_version_id {
            validate_safe_id("custom forge version id", custom_id)?;
        }
        if cancel.is_cancelled() {
            return Err(CoreError::Cancelled);
        }

        let minecraft_jar_path =
            ensure_parent_minecraft_jar(&options.shared_dir, mc_version).await?;
        let work_dir =
            std::env::temp_dir().join(format!("silex-forge-{}", Uuid::new_v4().simple()));
        tokio::fs::create_dir_all(&work_dir)
            .await
            .map_err(|source| io_err(&work_dir, source))?;
        let _cleanup = TempWorkDirGuard(work_dir.clone());

        let installer_jar_path = self
            .download_installer(
                mc_version,
                forge_version,
                options,
                &work_dir,
                &cancel,
                progress.as_ref(),
            )
            .await?;

        let libraries_root = options.shared_dir.join("libraries");
        let jar_for_unpack = installer_jar_path.clone();
        let libs_for_unpack = libraries_root.clone();
        let unpacked = tokio::task::spawn_blocking(move || {
            unpack_forge_installer(&jar_for_unpack, &libs_for_unpack)
        })
        .await
        .map_err(|err| join_io_err(&installer_jar_path, err))??;
        let extracted_files = unpacked.extracted_paths.len();
        emit_event(
            progress.as_ref(),
            ForgeInstallEvent::ExtractingInstaller {
                mode: unpacked.mode,
                extracted_files,
            },
        );

        let mut all_libs = match &unpacked.modern_profile {
            Some(profile) => profile.libraries.clone(),
            None => Vec::new(),
        };
        all_libs.extend(unpacked.version_meta.libraries.iter().cloned());
        let (total_libraries, downloaded_libraries, skipped_libraries) =
            download_installer_libraries(
                &self.downloader,
                &all_libs,
                &unpacked.extracted_paths,
                &libraries_root,
                &options.rule_context,
                &cancel,
                wrap_download_cb(progress.as_ref()),
                |total| {
                    emit_event(
                        progress.as_ref(),
                        ForgeInstallEvent::DownloadingLibraries {
                            total_libraries: total,
                        },
                    );
                },
            )
            .await?;

        let processor_report = run_forge_processors(
            unpacked.modern_profile,
            ForgeProcessorCtx {
                options,
                installer_jar_path: &installer_jar_path,
                work_dir: &work_dir,
                minecraft_jar_path: &minecraft_jar_path,
                mc_version,
            },
            cancel,
            progress.as_ref(),
        )
        .await?;

        let (version_id, version_json_path, instance) = finalize_forge_metadata(
            unpacked.version_meta,
            mc_version,
            forge_version,
            options,
            progress.as_ref(),
        )
        .await?;

        emit_event(
            progress.as_ref(),
            ForgeInstallEvent::Completed {
                version_id: version_id.clone(),
                mode: unpacked.mode,
                processor_report: processor_report.clone(),
            },
        );

        Ok(ForgeInstallReport {
            version_id,
            mc_version: mc_version.to_owned(),
            loader_version: forge_version.to_owned(),
            mode: unpacked.mode,
            version_json_path,
            extracted_files,
            total_libraries,
            downloaded_libraries,
            skipped_libraries,
            processor_report,
            instance,
        })
    }

    async fn download_installer(
        &self,
        mc_version: &str,
        forge_version: &str,
        options: &ForgeInstallOptions,
        work_dir: &Path,
        cancel: &CancellationToken,
        progress: Option<&ForgeProgressCallback>,
    ) -> Result<PathBuf> {
        let installer_url = build_forge_installer_url(
            mc_version,
            forge_version,
            options.branch.as_deref(),
            &options.maven_base_url,
        );
        let installer_jar_path = work_dir.join("installer.jar");
        emit_event(
            progress,
            ForgeInstallEvent::DownloadingInstaller {
                version: forge_version.to_owned(),
            },
        );
        let task = DownloadTask::new(ResourceKind::Library, installer_url, &installer_jar_path);
        self.downloader
            .download_file(&task, cancel.clone(), wrap_download_cb(progress))
            .await?;
        Ok(installer_jar_path)
    }
}

pub(super) fn emit_event(callback: Option<&ForgeProgressCallback>, event: ForgeInstallEvent) {
    if let Some(cb) = callback {
        cb(event);
    }
}

fn wrap_download_cb(callback: Option<&ForgeProgressCallback>) -> Option<ProgressCallback> {
    callback.map(|cb| {
        let cb = Arc::clone(cb);
        Arc::new(move |event: DownloadProgressEvent| {
            cb(ForgeInstallEvent::DownloadProgress(event));
        }) as ProgressCallback
    })
}

pub(super) fn wrap_processor_cb(
    callback: Option<&ForgeProgressCallback>,
) -> Option<ProcessorProgressCallback> {
    callback.map(|cb| {
        let cb = Arc::clone(cb);
        Arc::new(move |event: ProcessorEvent| {
            cb(ForgeInstallEvent::Processor(event));
        }) as ProcessorProgressCallback
    })
}

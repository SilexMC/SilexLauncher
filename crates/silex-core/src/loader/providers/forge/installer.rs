//! Forge 安装器（兼容现代 1.13+ Processor 协议与经典 1.12.2 及以下 `versionInfo` 协议）。

use std::sync::Arc;

use tokio_util::sync::CancellationToken;

use crate::error::{CoreError, Result};
use crate::instance::LoaderKind;
use crate::loader::common::{
    FinalizeMetadataRequest, InstallerLibraryDownload, create_temp_work_dir,
    download_installer_jar, download_installer_libraries, emit_event, ensure_parent_minecraft_jar,
    finalize_loader_metadata, wrap_download_cb,
};
use crate::loader::providers::forge::steps::{
    ForgeProcessorCtx, run_forge_processors, unpack_forge_installer,
};
use crate::loader::providers::forge::types::{
    FORGE_MAVEN_BASE_URL, FORGE_METADATA_URL, ForgeInstallEvent, ForgeInstallOptions,
    ForgeInstallReport, ForgeProgressCallback, ForgeVersionEntry, build_forge_installer_url,
    parse_forge_version_list,
};
use crate::loader::{fetch_text_with_mirror, validate_safe_id};
use crate::net::{Downloader, DownloaderConfig, MirrorProvider, ResourceKind};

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
        let work_dir = create_temp_work_dir("silex-forge").await?;

        let installer_url = build_forge_installer_url(
            mc_version,
            forge_version,
            options.branch.as_deref(),
            &options.maven_base_url,
        );
        emit_event(
            progress.as_ref(),
            ForgeInstallEvent::DownloadingInstaller {
                version: forge_version.to_owned(),
            },
        );
        let installer_jar_path = download_installer_jar(
            &self.downloader,
            &installer_url,
            work_dir.path(),
            &cancel,
            wrap_download_cb(progress.as_ref(), ForgeInstallEvent::DownloadProgress),
        )
        .await?;

        let libraries_root = options.shared_dir.join("libraries");
        let (unpacked, installer_jar_path, libraries_root) =
            tokio::task::spawn_blocking(move || {
                let unpacked = unpack_forge_installer(&installer_jar_path, &libraries_root)?;
                Ok::<_, CoreError>((unpacked, installer_jar_path, libraries_root))
            })
            .await
            .map_err(|err| CoreError::join_io(&options.shared_dir, &err))??;
        let extracted_files = unpacked.extracted_paths.len();
        emit_event(
            progress.as_ref(),
            ForgeInstallEvent::ExtractingInstaller {
                mode: unpacked.mode,
                extracted_files,
            },
        );

        let profile_libs = unpacked
            .modern_profile
            .as_ref()
            .map_or(&[][..], |p| p.libraries.as_slice());
        let (total_libraries, downloaded_libraries, skipped_libraries) =
            download_installer_libraries(
                InstallerLibraryDownload {
                    downloader: &self.downloader,
                    library_slices: &[profile_libs, &unpacked.version_meta.libraries],
                    extracted_paths: &unpacked.extracted_paths,
                    libraries_root: &libraries_root,
                    rule_context: &options.rule_context,
                    cancel: &cancel,
                    dl_cb: wrap_download_cb(progress.as_ref(), ForgeInstallEvent::DownloadProgress),
                },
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
                work_dir: work_dir.path(),
                minecraft_jar_path: &minecraft_jar_path,
                mc_version,
            },
            cancel,
            progress.as_ref(),
        )
        .await?;

        let (version_id, version_json_path, instance) = finalize_loader_metadata(
            unpacked.version_meta,
            FinalizeMetadataRequest {
                shared_dir: &options.shared_dir,
                mc_version,
                loader_version: forge_version,
                custom_version_id: options.custom_version_id.as_deref(),
                bind_instance: options.bind_instance.as_ref(),
                kind: LoaderKind::Forge,
                loader_label: "forge",
            },
            |version_id| {
                emit_event(
                    progress.as_ref(),
                    ForgeInstallEvent::WritingVersionMetadata {
                        version_id: version_id.to_owned(),
                    },
                );
            },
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
}

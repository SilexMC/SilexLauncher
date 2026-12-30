//! NeoForge 安装器（支持 1.20.1 过渡版与 1.20.2+ 现代版）。

use std::fs::File;
use std::path::Path;
use std::sync::Arc;

use serde::Deserialize;
use tokio_util::sync::CancellationToken;
use zip::ZipArchive;

use crate::error::{CoreError, Result};
use crate::instance::LoaderKind;
use crate::loader::common::{
    FinalizeMetadataRequest, InstallerLibraryDownload, UnpackedModernInstaller,
    create_temp_work_dir, download_installer_jar, download_installer_libraries, emit_event,
    finalize_loader_metadata, unpack_modern_installer_archive, wrap_download_cb, wrap_processor_cb,
};
use crate::loader::processor::{
    InstallProfile, ProcessorRunContext, ProcessorRunner, read_zip_entry_string,
};
use crate::loader::providers::neoforge::steps::validate_and_locate_parent_jar;
use crate::loader::providers::neoforge::types::{
    NEOFORGE_API_BASE_URL, NEOFORGE_MAVEN_BASE_URL, NeoForgeInstallEvent, NeoForgeInstallOptions,
    NeoForgeInstallReport, NeoForgeProgressCallback, NeoForgeVersionEntry, build_installer_url,
    filter_neoforge_versions,
};
use crate::loader::{fetch_text_with_mirror, validate_safe_id};
use crate::net::{Downloader, DownloaderConfig, MirrorProvider, ResourceKind};

/// NeoForge 安装器。
#[derive(Clone)]
pub struct NeoForgeInstaller {
    client: reqwest::Client,
    mirror: Arc<dyn MirrorProvider>,
    downloader: Downloader,
}

impl NeoForgeInstaller {
    /// 使用共享 HTTP 客户端、镜像源路由器与下载器配置构造 NeoForge 安装器。
    pub fn new(
        client: reqwest::Client,
        mirror: Arc<dyn MirrorProvider>,
        downloader_config: DownloaderConfig,
    ) -> Result<Self> {
        let downloader = Downloader::new(client.clone(), Arc::clone(&mirror), downloader_config)?;
        Ok(Self::with_downloader(client, mirror, downloader))
    }

    /// 复用外部共享 [`Downloader`] 构造 NeoForge 安装器。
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

    /// 查询兼容指定 Minecraft 版本的 NeoForge 版本列表（最新在前，支持镜像回退）。
    pub async fn list_versions(
        &self,
        mc_version: &str,
        api_base_url: Option<&str>,
        maven_base_url: Option<&str>,
        cancel: CancellationToken,
    ) -> Result<Vec<NeoForgeVersionEntry>> {
        validate_safe_id("minecraft version", mc_version)?;
        let api_base = api_base_url
            .unwrap_or(NEOFORGE_API_BASE_URL)
            .trim_end_matches('/');
        let maven_base = maven_base_url
            .unwrap_or(NEOFORGE_MAVEN_BASE_URL)
            .trim_end_matches('/');

        let artifact = if mc_version == "1.20.1" {
            "net/neoforged/forge"
        } else {
            "net/neoforged/neoforge"
        };
        let url = format!("{api_base}/{artifact}");
        let body = fetch_text_with_mirror(
            &self.client,
            self.mirror.as_ref(),
            ResourceKind::LoaderMetadata,
            &url,
            &cancel,
        )
        .await?;

        #[derive(Deserialize)]
        struct VersionsResponse {
            #[serde(default)]
            versions: Vec<String>,
        }
        let parsed: VersionsResponse =
            serde_json::from_str(&body).map_err(|err| CoreError::InvalidMetadata {
                detail: format!("failed to parse neoforge version list json: {err}"),
            })?;

        Ok(filter_neoforge_versions(
            mc_version,
            &parsed.versions,
            maven_base,
        ))
    }

    /// 下载安装器、解包内嵌依赖、并发下载库、执行受控 Processor 并绑定目标实例。
    pub async fn install(
        &self,
        mc_version: &str,
        neoforge_version: &str,
        options: &NeoForgeInstallOptions,
        cancel: CancellationToken,
        progress: Option<NeoForgeProgressCallback>,
    ) -> Result<NeoForgeInstallReport> {
        let minecraft_jar_path =
            validate_and_locate_parent_jar(mc_version, neoforge_version, options).await?;
        if cancel.is_cancelled() {
            return Err(CoreError::Cancelled);
        }

        let work_dir = create_temp_work_dir("silex-neoforge").await?;

        let installer_url = build_installer_url(
            mc_version,
            neoforge_version,
            options.maven_base_url.trim_end_matches('/'),
        );
        emit_event(
            progress.as_ref(),
            NeoForgeInstallEvent::DownloadingInstaller {
                version: neoforge_version.to_owned(),
            },
        );
        let installer_jar_path = download_installer_jar(
            &self.downloader,
            &installer_url,
            work_dir.path(),
            &cancel,
            wrap_download_cb(progress.as_ref(), NeoForgeInstallEvent::DownloadProgress),
        )
        .await?;

        let libraries_root = options.shared_dir.join("libraries");
        let (unpacked, installer_jar_path, libraries_root) =
            tokio::task::spawn_blocking(move || {
                let unpacked = unpack_neoforge_installer(&installer_jar_path, &libraries_root)?;
                Ok::<_, CoreError>((unpacked, installer_jar_path, libraries_root))
            })
            .await
            .map_err(|err| CoreError::join_io(&options.shared_dir, &err))??;
        let extracted_maven_files = unpacked.extracted_paths.len();
        emit_event(
            progress.as_ref(),
            NeoForgeInstallEvent::ExtractingInstaller {
                extracted_files: extracted_maven_files,
            },
        );

        let (total_libraries, downloaded_libraries, skipped_libraries) =
            download_installer_libraries(
                InstallerLibraryDownload {
                    downloader: &self.downloader,
                    library_slices: &[
                        &unpacked.profile.libraries,
                        &unpacked.version_meta.libraries,
                    ],
                    extracted_paths: &unpacked.extracted_paths,
                    libraries_root: &libraries_root,
                    rule_context: &options.rule_context,
                    cancel: &cancel,
                    dl_cb: wrap_download_cb(
                        progress.as_ref(),
                        NeoForgeInstallEvent::DownloadProgress,
                    ),
                },
                |total| {
                    emit_event(
                        progress.as_ref(),
                        NeoForgeInstallEvent::DownloadingLibraries {
                            total_libraries: total,
                        },
                    );
                },
            )
            .await?;

        let proc_work_dir = work_dir.path().join("data");
        let proc_ctx = ProcessorRunContext {
            shared_dir: &options.shared_dir,
            installer_jar_path: &installer_jar_path,
            work_dir: &proc_work_dir,
            minecraft_jar_path: &minecraft_jar_path,
            minecraft_version: mc_version,
            java_executable: &options.java_executable,
            sanitizer: &options.sanitizer,
        };
        let processor_report = ProcessorRunner::run_owned(
            unpacked.profile,
            proc_ctx,
            cancel,
            wrap_processor_cb(progress.as_ref(), NeoForgeInstallEvent::Processor),
        )
        .await?;

        let (version_id, version_json_path, instance) = finalize_loader_metadata(
            unpacked.version_meta,
            FinalizeMetadataRequest {
                shared_dir: &options.shared_dir,
                mc_version,
                loader_version: neoforge_version,
                custom_version_id: options.custom_version_id.as_deref(),
                bind_instance: options.bind_instance.as_ref(),
                kind: LoaderKind::NeoForge,
                loader_label: "neoforge",
            },
            |version_id| {
                emit_event(
                    progress.as_ref(),
                    NeoForgeInstallEvent::WritingVersionMetadata {
                        version_id: version_id.to_owned(),
                    },
                );
            },
        )
        .await?;

        emit_event(
            progress.as_ref(),
            NeoForgeInstallEvent::Completed {
                version_id: version_id.clone(),
                processor_report: processor_report.clone(),
            },
        );

        Ok(NeoForgeInstallReport {
            version_id,
            mc_version: mc_version.to_owned(),
            loader_version: neoforge_version.to_owned(),
            version_json_path,
            extracted_maven_files,
            total_libraries,
            downloaded_libraries,
            skipped_libraries,
            processor_report,
            instance,
        })
    }
}

fn unpack_neoforge_installer(
    installer_jar: &Path,
    libraries_dir: &Path,
) -> Result<UnpackedModernInstaller> {
    let file = File::open(installer_jar).map_err(|source| CoreError::io(installer_jar, source))?;
    let mut archive = ZipArchive::new(file).map_err(|err| CoreError::InvalidMetadata {
        detail: format!("failed to open neoforge installer jar: {err}"),
    })?;
    let profile_raw = read_zip_entry_string(&mut archive, "install_profile.json")?;
    let profile = InstallProfile::from_json_str(&profile_raw)?;
    unpack_modern_installer_archive(&mut archive, profile, libraries_dir)
}

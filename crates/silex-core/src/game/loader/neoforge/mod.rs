//! NeoForge 安装器（支持 1.20.1 过渡版与 1.20.2+ 现代版）。

mod steps;
mod types;

use std::fs::File;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde::Deserialize;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;
use zip::ZipArchive;

use crate::error::{CoreError, Result};
use crate::game::loader::common::{
    UnpackedModernInstaller, download_installer_libraries, join_io_err,
    unpack_modern_installer_archive,
};
use crate::game::loader::exec::TempWorkDirGuard;
use crate::game::loader::processor::{
    InstallProfile, ProcessorEvent, ProcessorProgressCallback, ProcessorRunOptions,
    ProcessorRunner, read_zip_entry_string,
};
use crate::game::loader::{fetch_text_with_mirror, io_err, validate_safe_id};
use crate::platform::net::{
    DownloadProgressEvent, DownloadTask, Downloader, DownloaderConfig, MirrorProvider,
    ProgressCallback, ResourceKind,
};

use steps::{finalize_neoforge_metadata, validate_and_locate_parent_jar};
pub use types::{
    NEOFORGE_API_BASE_URL, NEOFORGE_MAVEN_BASE_URL, NeoForgeInstallEvent, NeoForgeInstallOptions,
    NeoForgeInstallReport, NeoForgeProgressCallback, NeoForgeVersionEntry,
    filter_neoforge_versions, neoforge_version_prefix,
};

use types::build_installer_url;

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

        let work_dir =
            std::env::temp_dir().join(format!("silex-neoforge-{}", Uuid::new_v4().simple()));
        tokio::fs::create_dir_all(&work_dir)
            .await
            .map_err(|source| io_err(&work_dir, source))?;
        let _cleanup = TempWorkDirGuard(work_dir.clone());

        let installer_jar_path = self
            .download_installer(
                mc_version,
                neoforge_version,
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
            unpack_neoforge_installer(&jar_for_unpack, &libs_for_unpack)
        })
        .await
        .map_err(|err| join_io_err(&installer_jar_path, err))??;
        let extracted_maven_files = unpacked.extracted_paths.len();
        emit_event(
            progress.as_ref(),
            NeoForgeInstallEvent::ExtractingInstaller {
                extracted_files: extracted_maven_files,
            },
        );

        let mut all_libs = unpacked.profile.libraries.clone();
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
                        NeoForgeInstallEvent::DownloadingLibraries {
                            total_libraries: total,
                        },
                    );
                },
            )
            .await?;

        let proc_opts = ProcessorRunOptions {
            shared_dir: options.shared_dir.clone(),
            installer_jar_path,
            work_dir: work_dir.join("data"),
            minecraft_jar_path,
            minecraft_version: mc_version.to_owned(),
            java_executable: options.java_executable.clone(),
            sanitizer: options.sanitizer.clone(),
        };
        let processor_report = ProcessorRunner::run(
            &unpacked.profile,
            &proc_opts,
            cancel,
            wrap_processor_cb(progress.as_ref()),
        )
        .await?;

        let (version_id, version_json_path, instance) = finalize_neoforge_metadata(
            unpacked.version_meta,
            mc_version,
            neoforge_version,
            options,
            progress.as_ref(),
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

    async fn download_installer(
        &self,
        mc_version: &str,
        neoforge_version: &str,
        options: &NeoForgeInstallOptions,
        work_dir: &Path,
        cancel: &CancellationToken,
        progress: Option<&NeoForgeProgressCallback>,
    ) -> Result<PathBuf> {
        let installer_url = build_installer_url(
            mc_version,
            neoforge_version,
            options.maven_base_url.trim_end_matches('/'),
        );
        let installer_jar_path = work_dir.join("installer.jar");
        emit_event(
            progress,
            NeoForgeInstallEvent::DownloadingInstaller {
                version: neoforge_version.to_owned(),
            },
        );
        let task = DownloadTask::new(ResourceKind::Library, installer_url, &installer_jar_path);
        self.downloader
            .download_file(&task, cancel.clone(), wrap_download_cb(progress))
            .await?;
        Ok(installer_jar_path)
    }
}

fn unpack_neoforge_installer(
    installer_jar: &Path,
    libraries_dir: &Path,
) -> Result<UnpackedModernInstaller> {
    let file = File::open(installer_jar).map_err(|source| io_err(installer_jar, source))?;
    let mut archive = ZipArchive::new(file).map_err(|err| CoreError::InvalidMetadata {
        detail: format!("failed to open neoforge installer jar: {err}"),
    })?;
    let profile_raw = read_zip_entry_string(&mut archive, "install_profile.json")?;
    let profile = InstallProfile::from_json_str(&profile_raw)?;
    unpack_modern_installer_archive(&mut archive, profile, libraries_dir)
}

pub(super) fn emit_event(callback: Option<&NeoForgeProgressCallback>, event: NeoForgeInstallEvent) {
    if let Some(cb) = callback {
        cb(event);
    }
}

fn wrap_download_cb(callback: Option<&NeoForgeProgressCallback>) -> Option<ProgressCallback> {
    callback.map(|cb| {
        let cb = Arc::clone(cb);
        Arc::new(move |event: DownloadProgressEvent| {
            cb(NeoForgeInstallEvent::DownloadProgress(event));
        }) as ProgressCallback
    })
}

fn wrap_processor_cb(
    callback: Option<&NeoForgeProgressCallback>,
) -> Option<ProcessorProgressCallback> {
    callback.map(|cb| {
        let cb = Arc::clone(cb);
        Arc::new(move |event: ProcessorEvent| {
            cb(NeoForgeInstallEvent::Processor(event));
        }) as ProcessorProgressCallback
    })
}

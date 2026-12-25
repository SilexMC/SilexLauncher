//! NeoForge 安装器（支持 1.20.1 过渡版与 1.20.2+ 现代版）。

mod types;

use std::collections::BTreeSet;
use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde::Deserialize;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;
use zip::ZipArchive;

use crate::error::{CoreError, Result};
use crate::game::loader::exec::TempWorkDirGuard;
use crate::game::loader::processor::{
    InstallProfile, ProcessorEvent, ProcessorProgressCallback, ProcessorRunOptions,
    ProcessorRunner, extract_embedded_maven_paths, join_safe_relative_path, read_zip_entry_string,
};
use crate::game::loader::{fetch_text_with_mirror, io_err, validate_safe_id, write_text_atomic};
use crate::instance::{InstanceManager, LoaderKind, LoaderSpec};
use crate::minecraft::{VersionMetadata, extract_library_download_tasks, resolve_libraries};
use crate::net::{
    DownloadProgressEvent, DownloadTask, Downloader, DownloaderConfig, MirrorProvider,
    ProgressCallback, ResourceKind,
};

pub use types::{
    NEOFORGE_API_BASE_URL, NEOFORGE_MAVEN_BASE_URL, NeoForgeInstallEvent, NeoForgeInstallOptions,
    NeoForgeInstallReport, NeoForgeProgressCallback, NeoForgeVersionEntry,
    filter_neoforge_versions, neoforge_version_prefix,
};

use types::{BROKEN_LEGACY_VERSION, build_installer_url};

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
        Ok(Self {
            client,
            mirror,
            downloader,
        })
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
        validate_safe_id("minecraft version", mc_version)?;
        validate_safe_id("neoforge version", neoforge_version)?;
        if mc_version == "1.20.1"
            && neoforge_version
                .strip_prefix("1.20.1-")
                .unwrap_or(neoforge_version)
                == BROKEN_LEGACY_VERSION
        {
            return Err(CoreError::InvalidConfig {
                detail: format!(
                    "neoforge legacy version '{BROKEN_LEGACY_VERSION}' is known broken and unavailable"
                ),
            });
        }
        if let Some(custom_id) = &options.custom_version_id {
            validate_safe_id("custom neoforge version id", custom_id)?;
        }
        if cancel.is_cancelled() {
            return Err(CoreError::Cancelled);
        }

        let minecraft_jar_path = options
            .shared_dir
            .join("versions")
            .join(mc_version)
            .join(format!("{mc_version}.jar"));
        if !minecraft_jar_path.is_file() {
            return Err(CoreError::InvalidMetadata {
                detail: format!(
                    "parent minecraft client jar not found: {}",
                    minecraft_jar_path.display()
                ),
            });
        }

        let work_dir =
            std::env::temp_dir().join(format!("silex-neoforge-{}", Uuid::new_v4().simple()));
        fs::create_dir_all(&work_dir).map_err(|source| io_err(&work_dir, source))?;
        let _cleanup = TempWorkDirGuard(work_dir.clone());

        let installer_url = build_installer_url(
            mc_version,
            neoforge_version,
            options.maven_base_url.trim_end_matches('/'),
        );
        let installer_jar_path = work_dir.join("installer.jar");
        emit_event(
            progress.as_ref(),
            NeoForgeInstallEvent::DownloadingInstaller {
                version: neoforge_version.to_owned(),
            },
        );
        let dl_cb = wrap_download_cb(progress.as_ref());
        let installer_task =
            DownloadTask::new(ResourceKind::Library, installer_url, &installer_jar_path);
        self.downloader
            .download_file(&installer_task, cancel.clone(), dl_cb.clone())
            .await?;

        let libraries_root = options.shared_dir.join("libraries");
        let (profile, mut version_meta, extracted_paths) =
            unpack_installer(&installer_jar_path, &libraries_root)?;
        let extracted_maven_files = extracted_paths.len();
        emit_event(
            progress.as_ref(),
            NeoForgeInstallEvent::ExtractingInstaller {
                extracted_files: extracted_maven_files,
            },
        );

        let mut all_libs = profile.libraries.clone();
        all_libs.extend(version_meta.libraries.iter().cloned());
        let resolved_libs = resolve_libraries(&all_libs, &options.rule_context, &libraries_root)?;
        let extracted_set: BTreeSet<PathBuf> = extracted_paths.into_iter().collect();
        let tasks: Vec<DownloadTask> = extract_library_download_tasks(&resolved_libs)
            .into_iter()
            .filter(|task| !extracted_set.contains(&task.destination))
            .collect();
        let total_libraries = tasks.len();
        emit_event(
            progress.as_ref(),
            NeoForgeInstallEvent::DownloadingLibraries { total_libraries },
        );
        let outcomes = self
            .downloader
            .download_batch(tasks, cancel.clone(), dl_cb)
            .await?;
        let (mut downloaded_libraries, mut skipped_libraries) = (0usize, 0usize);
        for outcome in &outcomes {
            if outcome.skipped {
                skipped_libraries += 1;
            } else {
                downloaded_libraries += 1;
            }
        }

        let proc_opts = ProcessorRunOptions {
            shared_dir: options.shared_dir.clone(),
            installer_jar_path,
            work_dir: work_dir.join("data"),
            minecraft_jar_path,
            minecraft_version: mc_version.to_owned(),
            java_executable: options.java_executable.clone(),
            sanitizer: options.sanitizer.clone(),
        };
        let proc_cb = wrap_processor_cb(progress.as_ref());
        let processor_report = ProcessorRunner::run(&profile, &proc_opts, cancel, proc_cb).await?;

        let version_id = match &options.custom_version_id {
            Some(custom) => custom.clone(),
            None => {
                validate_safe_id("neoforge version id", &version_meta.id)?;
                version_meta.id.clone()
            }
        };
        version_meta.id = version_id.clone();
        if version_meta
            .inherits_from
            .as_deref()
            .is_none_or(|p| p.trim().is_empty())
        {
            version_meta.inherits_from = Some(mc_version.to_owned());
        } else if let Some(parent) = version_meta.inherits_from.as_deref() {
            validate_safe_id("neoforge inheritsFrom", parent)?;
        }

        let version_json_path = options
            .shared_dir
            .join("versions")
            .join(&version_id)
            .join(format!("{version_id}.json"));
        let serialized = serde_json::to_string_pretty(&version_meta).map_err(|err| {
            CoreError::InvalidMetadata {
                detail: format!("failed to serialize neoforge version metadata: {err}"),
            }
        })?;
        write_text_atomic(&version_json_path, &serialized)?;

        let instance = match &options.bind_instance {
            Some(binding) => {
                let manager = InstanceManager::new(binding.layout.clone());
                let spec = LoaderSpec::new(LoaderKind::NeoForge, neoforge_version)
                    .with_version_id(&version_id);
                Some(manager.update_loader(&binding.instance_id, spec)?)
            }
            None => None,
        };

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

fn unpack_installer(
    installer_jar: &Path,
    libraries_dir: &Path,
) -> Result<(InstallProfile, VersionMetadata, Vec<PathBuf>)> {
    let file = File::open(installer_jar).map_err(|source| io_err(installer_jar, source))?;
    let mut archive = ZipArchive::new(file).map_err(|err| CoreError::InvalidMetadata {
        detail: format!("failed to open neoforge installer jar: {err}"),
    })?;
    let profile_raw = read_zip_entry_string(&mut archive, "install_profile.json")?;
    let profile = InstallProfile::from_json_str(&profile_raw)?;

    let version_entry_name = profile
        .json
        .as_deref()
        .map(|s| s.strip_prefix('/').unwrap_or(s))
        .filter(|s| !s.is_empty())
        .unwrap_or("version.json");
    let _ = join_safe_relative_path(Path::new("zip_root"), version_entry_name)?;
    let version_raw = read_zip_entry_string(&mut archive, version_entry_name)?;
    let version_meta = VersionMetadata::from_json_str(&version_raw)?;

    let extracted = extract_embedded_maven_paths(&mut archive, libraries_dir)?;
    Ok((profile, version_meta, extracted))
}

fn emit_event(callback: Option<&NeoForgeProgressCallback>, event: NeoForgeInstallEvent) {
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

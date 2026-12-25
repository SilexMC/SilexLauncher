//! Forge 安装器（兼容现代 1.13+ Processor 协议与经典 1.12.2 及以下 `versionInfo` 协议）。

mod legacy;
mod types;

use std::collections::BTreeSet;
use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde_json::Value;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;
use zip::ZipArchive;

use crate::error::{CoreError, Result};
use crate::game::loader::exec::TempWorkDirGuard;
use crate::game::loader::processor::{
    InstallProfile, ProcessorEvent, ProcessorExecutionReport, ProcessorProgressCallback,
    ProcessorRunOptions, ProcessorRunner, extract_embedded_maven_paths, join_safe_relative_path,
    read_zip_entry_string,
};
use crate::game::loader::{fetch_text_with_mirror, io_err, validate_safe_id, write_text_atomic};
use crate::instance::{InstanceManager, LoaderKind, LoaderSpec};
use crate::minecraft::{VersionMetadata, extract_library_download_tasks, resolve_libraries};
use crate::net::{
    DownloadProgressEvent, DownloadTask, Downloader, DownloaderConfig, MirrorProvider,
    ProgressCallback, ResourceKind,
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
        Ok(Self {
            client,
            mirror,
            downloader,
        })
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
            std::env::temp_dir().join(format!("silex-forge-{}", Uuid::new_v4().simple()));
        fs::create_dir_all(&work_dir).map_err(|source| io_err(&work_dir, source))?;
        let _cleanup = TempWorkDirGuard(work_dir.clone());

        let installer_url = build_forge_installer_url(
            mc_version,
            forge_version,
            options.branch.as_deref(),
            &options.maven_base_url,
        );
        let installer_jar_path = work_dir.join("installer.jar");
        emit_event(
            progress.as_ref(),
            ForgeInstallEvent::DownloadingInstaller {
                version: forge_version.to_owned(),
            },
        );
        let dl_cb = wrap_download_cb(progress.as_ref());
        let installer_task =
            DownloadTask::new(ResourceKind::Library, installer_url, &installer_jar_path);
        self.downloader
            .download_file(&installer_task, cancel.clone(), dl_cb.clone())
            .await?;

        let libraries_root = options.shared_dir.join("libraries");
        let unpacked = unpack_forge_installer(&installer_jar_path, &libraries_root)?;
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
        let mut version_meta = unpacked.version_meta;
        all_libs.extend(version_meta.libraries.iter().cloned());

        let resolved_libs = resolve_libraries(&all_libs, &options.rule_context, &libraries_root)?;
        let extracted_set: BTreeSet<PathBuf> = unpacked.extracted_paths.into_iter().collect();
        let tasks: Vec<DownloadTask> = extract_library_download_tasks(&resolved_libs)
            .into_iter()
            .filter(|task| !extracted_set.contains(&task.destination))
            .collect();
        let total_libraries = tasks.len();

        emit_event(
            progress.as_ref(),
            ForgeInstallEvent::DownloadingLibraries { total_libraries },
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

        let processor_report = match unpacked.modern_profile {
            Some(profile) => {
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
                ProcessorRunner::run(&profile, &proc_opts, cancel, proc_cb).await?
            }
            None => ProcessorExecutionReport {
                total_steps: 0,
                executed_steps: 0,
                skipped_steps: 0,
            },
        };

        let version_id = match &options.custom_version_id {
            Some(custom) => custom.clone(),
            None => {
                validate_safe_id("forge version id", &version_meta.id)?;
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
            validate_safe_id("forge inheritsFrom", parent)?;
        }

        let version_json_path = options
            .shared_dir
            .join("versions")
            .join(&version_id)
            .join(format!("{version_id}.json"));
        let serialized = serde_json::to_string_pretty(&version_meta).map_err(|err| {
            CoreError::InvalidMetadata {
                detail: format!("failed to serialize forge version metadata: {err}"),
            }
        })?;
        write_text_atomic(&version_json_path, &serialized)?;

        let instance = match &options.bind_instance {
            Some(binding) => {
                let manager = InstanceManager::new(binding.layout.clone());
                let spec =
                    LoaderSpec::new(LoaderKind::Forge, forge_version).with_version_id(&version_id);
                Some(manager.update_loader(&binding.instance_id, spec)?)
            }
            None => None,
        };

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

struct UnpackedForgeInstaller {
    mode: ForgeInstallMode,
    modern_profile: Option<InstallProfile>,
    version_meta: VersionMetadata,
    extracted_paths: Vec<PathBuf>,
}

fn unpack_forge_installer(
    installer_jar: &Path,
    libraries_dir: &Path,
) -> Result<UnpackedForgeInstaller> {
    let file = File::open(installer_jar).map_err(|source| io_err(installer_jar, source))?;
    let mut archive = ZipArchive::new(file).map_err(|err| CoreError::InvalidMetadata {
        detail: format!("failed to open forge installer jar: {err}"),
    })?;

    let profile_raw = read_zip_entry_string(&mut archive, "install_profile.json")?;
    let profile_value: Value =
        serde_json::from_str(&profile_raw).map_err(|err| CoreError::InvalidMetadata {
            detail: format!("failed to parse forge install_profile.json: {err}"),
        })?;

    let is_legacy =
        profile_value.get("install").is_some() && profile_value.get("versionInfo").is_some();
    if is_legacy {
        let (version_meta, universal_jar_path) =
            legacy::unpack_legacy_installer(&mut archive, &profile_value, libraries_dir)?;
        return Ok(UnpackedForgeInstaller {
            mode: ForgeInstallMode::Legacy,
            modern_profile: None,
            version_meta,
            extracted_paths: vec![universal_jar_path],
        });
    }

    let profile: InstallProfile =
        serde_json::from_value(profile_value).map_err(|err| CoreError::InvalidMetadata {
            detail: format!("failed to deserialize modern forge install_profile.json: {err}"),
        })?;
    let version_entry_name = profile
        .json
        .as_deref()
        .map(|s| s.strip_prefix('/').unwrap_or(s))
        .filter(|s| !s.is_empty())
        .unwrap_or("version.json");
    let _ = join_safe_relative_path(Path::new("zip_root"), version_entry_name)?;
    let version_raw = read_zip_entry_string(&mut archive, version_entry_name)?;
    let version_meta = VersionMetadata::from_json_str(&version_raw)?;
    let extracted_paths = extract_embedded_maven_paths(&mut archive, libraries_dir)?;

    Ok(UnpackedForgeInstaller {
        mode: ForgeInstallMode::Modern,
        modern_profile: Some(profile),
        version_meta,
        extracted_paths,
    })
}

fn emit_event(callback: Option<&ForgeProgressCallback>, event: ForgeInstallEvent) {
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

fn wrap_processor_cb(
    callback: Option<&ForgeProgressCallback>,
) -> Option<ProcessorProgressCallback> {
    callback.map(|cb| {
        let cb = Arc::clone(cb);
        Arc::new(move |event: ProcessorEvent| {
            cb(ForgeInstallEvent::Processor(event));
        }) as ProcessorProgressCallback
    })
}

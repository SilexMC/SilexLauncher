//! Forge 安装器阶段辅助函数（安装包解包、Processor 执行与元数据落盘）。

use std::fs::File;
use std::path::{Path, PathBuf};

use serde_json::Value;
use tokio_util::sync::CancellationToken;
use zip::ZipArchive;

use crate::error::{CoreError, Result};
use crate::loader::common::{unpack_modern_installer_archive, wrap_processor_cb};
use crate::loader::processor::{
    InstallProfile, ProcessorExecutionReport, ProcessorRunOptions, ProcessorRunner,
    read_zip_entry_string,
};
use crate::loader::providers::forge::legacy;
use crate::loader::providers::forge::{
    ForgeInstallEvent, ForgeInstallMode, ForgeInstallOptions, ForgeProgressCallback,
};
use crate::minecraft::VersionMetadata;

/// Forge 安装包解包结果。
pub(super) struct UnpackedForgeInstaller {
    pub(super) mode: ForgeInstallMode,
    pub(super) modern_profile: Option<InstallProfile>,
    pub(super) version_meta: VersionMetadata,
    pub(super) extracted_paths: Vec<PathBuf>,
}

/// 现代 Forge Processor 执行上下文。
pub(super) struct ForgeProcessorCtx<'a> {
    pub(super) options: &'a ForgeInstallOptions,
    pub(super) installer_jar_path: &'a Path,
    pub(super) work_dir: &'a Path,
    pub(super) minecraft_jar_path: &'a Path,
    pub(super) mc_version: &'a str,
}

/// 打开并解包 Forge 安装器 JAR（自动识别经典 1.12.2 与现代 1.13+ 协议）。
pub(super) fn unpack_forge_installer(
    installer_jar: &Path,
    libraries_dir: &Path,
) -> Result<UnpackedForgeInstaller> {
    let file = File::open(installer_jar).map_err(|source| CoreError::io(installer_jar, source))?;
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
    let unpacked = unpack_modern_installer_archive(&mut archive, profile, libraries_dir)?;

    Ok(UnpackedForgeInstaller {
        mode: ForgeInstallMode::Modern,
        modern_profile: Some(unpacked.profile),
        version_meta: unpacked.version_meta,
        extracted_paths: unpacked.extracted_paths,
    })
}

/// 按需执行现代 Forge Processor 后处理步骤。
pub(super) async fn run_forge_processors(
    modern_profile: Option<InstallProfile>,
    ctx: ForgeProcessorCtx<'_>,
    cancel: CancellationToken,
    progress: Option<&ForgeProgressCallback>,
) -> Result<ProcessorExecutionReport> {
    match modern_profile {
        Some(profile) => {
            let proc_opts = ProcessorRunOptions {
                shared_dir: ctx.options.shared_dir.clone(),
                installer_jar_path: ctx.installer_jar_path.to_path_buf(),
                work_dir: ctx.work_dir.join("data"),
                minecraft_jar_path: ctx.minecraft_jar_path.to_path_buf(),
                minecraft_version: ctx.mc_version.to_owned(),
                java_executable: ctx.options.java_executable.clone(),
                sanitizer: ctx.options.sanitizer.clone(),
            };
            ProcessorRunner::run(
                &profile,
                &proc_opts,
                cancel,
                wrap_processor_cb(progress, ForgeInstallEvent::Processor),
            )
            .await
        }
        None => Ok(ProcessorExecutionReport {
            total_steps: 0,
            executed_steps: 0,
            skipped_steps: 0,
        }),
    }
}

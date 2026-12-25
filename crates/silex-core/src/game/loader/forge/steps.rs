//! Forge 安装器阶段辅助函数（安装包解包、Processor 执行与元数据落盘）。

use std::fs::File;
use std::path::{Path, PathBuf};

use serde_json::Value;
use tokio_util::sync::CancellationToken;
use zip::ZipArchive;

use crate::error::{CoreError, Result};
use crate::game::loader::common::{
    bind_instance_loader, prepare_version_metadata, unpack_modern_installer_archive,
    write_version_metadata_atomic,
};
use crate::game::loader::forge::legacy;
use crate::game::loader::forge::{
    ForgeInstallEvent, ForgeInstallMode, ForgeInstallOptions, ForgeProgressCallback, emit_event,
    wrap_processor_cb,
};
use crate::game::loader::io_err;
use crate::game::loader::processor::{
    InstallProfile, ProcessorExecutionReport, ProcessorRunOptions, ProcessorRunner,
    read_zip_entry_string,
};
use crate::game::minecraft::VersionMetadata;
use crate::instance::{InstanceRecord, LoaderKind};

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
            ProcessorRunner::run(&profile, &proc_opts, cancel, wrap_processor_cb(progress)).await
        }
        None => Ok(ProcessorExecutionReport {
            total_steps: 0,
            executed_steps: 0,
            skipped_steps: 0,
        }),
    }
}

/// 异步原子写入 Forge 版本元数据 JSON 并可选绑定至目标独立实例。
pub(super) async fn finalize_forge_metadata(
    mut version_meta: VersionMetadata,
    mc_version: &str,
    forge_version: &str,
    options: &ForgeInstallOptions,
    progress: Option<&ForgeProgressCallback>,
) -> Result<(String, PathBuf, Option<InstanceRecord>)> {
    let version_id = prepare_version_metadata(
        &mut version_meta,
        mc_version,
        options.custom_version_id.as_deref(),
        "forge",
    )?;
    emit_event(
        progress,
        ForgeInstallEvent::WritingVersionMetadata {
            version_id: version_id.clone(),
        },
    );
    let version_json_path =
        write_version_metadata_atomic(&options.shared_dir, &version_id, &version_meta, "forge")
            .await?;
    let instance = bind_instance_loader(
        options.bind_instance.as_ref(),
        LoaderKind::Forge,
        forge_version,
        &version_id,
    )
    .await?;
    Ok((version_id, version_json_path, instance))
}

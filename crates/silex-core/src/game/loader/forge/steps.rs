//! Forge 安装器阶段辅助函数（父 JAR 校验、依赖解压、Processor 执行与元数据落盘）。

use std::fs::File;
use std::path::{Path, PathBuf};

use serde_json::Value;
use tokio_util::sync::CancellationToken;
use zip::ZipArchive;

use crate::error::{CoreError, Result};
use crate::game::loader::forge::legacy;
use crate::game::loader::forge::{
    ForgeInstallMode, ForgeInstallOptions, ForgeProgressCallback, wrap_processor_cb,
};
use crate::game::loader::processor::{
    InstallProfile, ProcessorExecutionReport, ProcessorRunOptions, ProcessorRunner,
    extract_embedded_maven_paths, join_safe_relative_path, read_zip_entry_string,
};
use crate::game::loader::{io_err, validate_safe_id, write_text_atomic};
use crate::instance::{InstanceManager, InstanceRecord, LoaderKind, LoaderSpec};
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

/// 校验父原版客户端 JAR 是否存在并返回其路径。
pub(super) fn ensure_parent_minecraft_jar(shared_dir: &Path, mc_version: &str) -> Result<PathBuf> {
    let jar = shared_dir
        .join("versions")
        .join(mc_version)
        .join(format!("{mc_version}.jar"));
    if !jar.is_file() {
        return Err(CoreError::InvalidMetadata {
            detail: format!("parent minecraft client jar not found: {}", jar.display()),
        });
    }
    Ok(jar)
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

/// 原子写入 Forge 版本元数据 JSON 并可选绑定至目标独立实例。
pub(super) fn finalize_forge_metadata(
    mut version_meta: VersionMetadata,
    mc_version: &str,
    forge_version: &str,
    options: &ForgeInstallOptions,
) -> Result<(String, PathBuf, Option<InstanceRecord>)> {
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
    let serialized =
        serde_json::to_string_pretty(&version_meta).map_err(|err| CoreError::InvalidMetadata {
            detail: format!("failed to serialize forge version metadata: {err}"),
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
    Ok((version_id, version_json_path, instance))
}

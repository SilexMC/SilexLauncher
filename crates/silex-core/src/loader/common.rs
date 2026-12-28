//! 四大 Mod Loader 安装器共用的异步校验、解包、依赖下载、元数据落盘与实例绑定辅助。

use std::collections::BTreeSet;
use std::fs::File;
use std::path::{Path, PathBuf};

use tokio_util::sync::CancellationToken;
use zip::ZipArchive;

use crate::error::{CoreError, Result};
use crate::instance::{InstanceManager, InstanceRecord, LoaderKind, LoaderSpec};
use crate::loader::processor::{
    InstallProfile, extract_embedded_maven_paths, read_zip_entry_string,
};
use crate::loader::write_text_atomic;
use crate::minecraft::{
    Library, RuleContext, VersionMetadata, extract_library_download_tasks, resolve_libraries,
};
use crate::net::{DownloadTask, Downloader, ProgressCallback};

/// 将安装完成的 Mod Loader 绑定到目标方案 A 独立实例的规格。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstanceBinding {
    /// 方案 A 存储根布局（`<silex_root>`）。
    pub layout: crate::config::StorageLayout,
    /// 目标独立实例稳定 ID。
    pub instance_id: String,
}

impl InstanceBinding {
    /// 基于存储布局与实例 ID 构造绑定描述。
    pub fn new(layout: crate::config::StorageLayout, instance_id: impl Into<String>) -> Self {
        Self {
            layout,
            instance_id: instance_id.into(),
        }
    }
}

/// 校验版本号或版本 ID 为单一安全路径片段。
///
/// 复用 [`crate::config::validate_safe_id`]（将错误映射为 [`CoreError::InvalidMetadata`]），
/// 并额外拒绝内部空白与 URL 保留字符（`#`、`&`、`%`）。
pub(crate) fn validate_safe_id(label: &str, value: &str) -> Result<()> {
    crate::config::validate_safe_id(label, value).map_err(|err| match err {
        CoreError::InvalidConfig { detail } => CoreError::InvalidMetadata { detail },
        other => other,
    })?;
    if value
        .chars()
        .any(|ch| ch.is_whitespace() || matches!(ch, '#' | '&' | '%'))
    {
        return Err(CoreError::InvalidMetadata {
            detail: format!("unsafe {label} '{value}'"),
        });
    }
    Ok(())
}

/// 构造路径关联的标准 I/O 错误。
pub(crate) fn io_err(path: &Path, source: std::io::Error) -> CoreError {
    CoreError::Io {
        path: path.to_path_buf(),
        source,
    }
}

/// 现代 Forge / NeoForge 安装包解包结果。
pub(super) struct UnpackedModernInstaller {
    pub(super) profile: InstallProfile,
    pub(super) version_meta: VersionMetadata,
    pub(super) extracted_paths: Vec<PathBuf>,
}

/// 异步校验父原版客户端 JAR 是否存在并返回其路径。
pub(super) async fn ensure_parent_minecraft_jar(
    shared_dir: &Path,
    mc_version: &str,
) -> Result<PathBuf> {
    let jar = shared_dir
        .join("versions")
        .join(mc_version)
        .join(format!("{mc_version}.jar"));
    let is_file = tokio::fs::metadata(&jar)
        .await
        .map(|meta| meta.is_file())
        .unwrap_or(false);
    if !is_file {
        return Err(CoreError::InvalidMetadata {
            detail: format!("parent minecraft client jar not found: {}", jar.display()),
        });
    }
    Ok(jar)
}

/// 校验并规范化 Loader 版本元数据的 `id` 与 `inherits_from` 字段。
pub(super) fn prepare_version_metadata(
    metadata: &mut VersionMetadata,
    mc_version: &str,
    custom_version_id: Option<&str>,
    loader_label: &str,
) -> Result<String> {
    let version_id = match custom_version_id {
        Some(custom) => custom.to_owned(),
        None => {
            validate_safe_id(&format!("{loader_label} version id"), &metadata.id)?;
            metadata.id.clone()
        }
    };
    metadata.id = version_id.clone();
    if metadata
        .inherits_from
        .as_deref()
        .is_none_or(|parent| parent.trim().is_empty())
    {
        metadata.inherits_from = Some(mc_version.to_owned());
    } else if let Some(parent) = metadata.inherits_from.as_deref() {
        validate_safe_id(&format!("{loader_label} inheritsFrom"), parent)?;
    }
    Ok(version_id)
}

/// 在阻塞线程池中以原子方式写入 `<shared_dir>/versions/<version_id>/<version_id>.json`。
pub(super) async fn write_version_metadata_atomic(
    shared_dir: &Path,
    version_id: &str,
    metadata: &VersionMetadata,
    loader_label: &str,
) -> Result<PathBuf> {
    let version_json_path = shared_dir
        .join("versions")
        .join(version_id)
        .join(format!("{version_id}.json"));
    let serialized =
        serde_json::to_string_pretty(metadata).map_err(|err| CoreError::InvalidMetadata {
            detail: format!("failed to serialize {loader_label} version metadata: {err}"),
        })?;
    let target = version_json_path.clone();
    tokio::task::spawn_blocking(move || write_text_atomic(&target, &serialized))
        .await
        .map_err(|err| join_io_err(&version_json_path, err))??;
    Ok(version_json_path)
}

/// 在阻塞线程池中将已安装 Loader 绑定到目标方案 A 独立实例。
pub(super) async fn bind_instance_loader(
    binding: Option<&InstanceBinding>,
    kind: LoaderKind,
    loader_version: &str,
    version_id: &str,
) -> Result<Option<InstanceRecord>> {
    let Some(binding) = binding else {
        return Ok(None);
    };
    let layout = binding.layout.clone();
    let err_path = layout.instances_dir();
    let instance_id = binding.instance_id.clone();
    let loader_version = loader_version.to_owned();
    let version_id = version_id.to_owned();

    let record = tokio::task::spawn_blocking(move || {
        let manager = InstanceManager::new(layout);
        let spec = LoaderSpec::new(kind, loader_version).with_version_id(version_id);
        manager.update_loader(&instance_id, spec)
    })
    .await
    .map_err(|err| join_io_err(&err_path, err))??;
    Ok(Some(record))
}

/// 解包现代 Forge / NeoForge 安装器中的 `version.json` 与内嵌 `maven/` 依赖。
pub(super) fn unpack_modern_installer_archive(
    archive: &mut ZipArchive<File>,
    profile: InstallProfile,
    libraries_dir: &Path,
) -> Result<UnpackedModernInstaller> {
    let version_entry_name = profile
        .json
        .as_deref()
        .map(|s| s.strip_prefix('/').unwrap_or(s))
        .filter(|s| !s.is_empty())
        .unwrap_or("version.json");
    let version_raw = read_zip_entry_string(archive, version_entry_name)?;
    let version_meta = VersionMetadata::from_json_str(&version_raw)?;
    let extracted_paths = extract_embedded_maven_paths(archive, libraries_dir)?;

    Ok(UnpackedModernInstaller {
        profile,
        version_meta,
        extracted_paths,
    })
}

/// 过滤已内嵌解压的依赖库后并发下载剩余依赖，返回 `(总数, 新下载数, 跳过数)`。
#[allow(clippy::too_many_arguments)]
pub(super) async fn download_installer_libraries<F>(
    downloader: &Downloader,
    libraries: &[Library],
    extracted_paths: &[PathBuf],
    libraries_root: &Path,
    rule_context: &RuleContext,
    cancel: &CancellationToken,
    dl_cb: Option<ProgressCallback>,
    on_total: F,
) -> Result<(usize, usize, usize)>
where
    F: FnOnce(usize),
{
    let resolved_libs = resolve_libraries(libraries, rule_context, libraries_root)?;
    let extracted_set: BTreeSet<PathBuf> = extracted_paths.iter().cloned().collect();
    let tasks: Vec<DownloadTask> = extract_library_download_tasks(&resolved_libs)
        .into_iter()
        .filter(|task| !extracted_set.contains(&task.destination))
        .collect();
    let total = tasks.len();
    on_total(total);
    let outcomes = downloader
        .download_batch(tasks, cancel.clone(), dl_cb)
        .await?;
    let skipped = outcomes.iter().filter(|o| o.skipped).count();
    Ok((total, outcomes.len() - skipped, skipped))
}

/// 将 `tokio::task::JoinError` 包装为路径关联的 [`CoreError::Io`]。
pub(super) fn join_io_err(path: &Path, err: tokio::task::JoinError) -> CoreError {
    io_err(
        path,
        std::io::Error::other(format!("blocking task failed: {err}")),
    )
}

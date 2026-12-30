//! 四大 Mod Loader 安装器共用的异步校验、解包、依赖下载、元数据落盘与实例绑定辅助。

use std::collections::HashSet;
use std::fs::File;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use tokio_util::sync::CancellationToken;
use uuid::Uuid;
use zip::ZipArchive;

use crate::error::{CoreError, Result};
use crate::instance::{InstanceManager, InstanceRecord, LoaderKind, LoaderSpec};
use crate::loader::exec::TempWorkDirGuard;
use crate::loader::processor::{
    InstallProfile, ProcessorEvent, ProcessorProgressCallback, extract_embedded_maven_paths,
    read_zip_entry_string,
};
use crate::loader::write_text_atomic;
use crate::minecraft::{
    Library, RuleContext, VersionMetadata, extract_library_download_tasks, resolve_libraries,
};
use crate::net::{DownloadProgressEvent, DownloadTask, Downloader, ProgressCallback, ResourceKind};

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
        Some(custom) => {
            metadata.id = custom.to_owned();
            custom.to_owned()
        }
        None => {
            validate_safe_id(&format!("{loader_label} version id"), &metadata.id)?;
            metadata.id.clone()
        }
    };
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
        .map_err(|err| CoreError::join_io(&version_json_path, err))??;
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
    .map_err(|err| CoreError::join_io(&err_path, err))??;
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

/// 安装器依赖库并发下载上下文。
pub(super) struct InstallerLibraryDownload<'a> {
    pub(super) downloader: &'a Downloader,
    pub(super) libraries: &'a [Library],
    pub(super) extracted_paths: &'a [PathBuf],
    pub(super) libraries_root: &'a Path,
    pub(super) rule_context: &'a RuleContext,
    pub(super) cancel: &'a CancellationToken,
    pub(super) dl_cb: Option<ProgressCallback>,
}

/// 过滤已内嵌解压的依赖库后并发下载剩余依赖，返回 `(总数, 新下载数, 跳过数)`。
pub(super) async fn download_installer_libraries<F>(
    req: InstallerLibraryDownload<'_>,
    on_total: F,
) -> Result<(usize, usize, usize)>
where
    F: FnOnce(usize),
{
    let resolved_libs = resolve_libraries(req.libraries, req.rule_context, req.libraries_root)?;
    let extracted_set: HashSet<&Path> = req.extracted_paths.iter().map(PathBuf::as_path).collect();
    let tasks: Vec<DownloadTask> = extract_library_download_tasks(&resolved_libs)
        .into_iter()
        .filter(|task| !extracted_set.contains(task.destination.as_path()))
        .collect();
    let total = tasks.len();
    on_total(total);
    let outcomes = req
        .downloader
        .download_batch(tasks, req.cancel.clone(), req.dl_cb)
        .await?;
    let skipped = outcomes.iter().filter(|o| o.skipped).count();
    Ok((total, outcomes.len() - skipped, skipped))
}

/// 若存在进度回调则派发一条强类型事件。
pub(super) fn emit_event<E>(callback: Option<&Arc<dyn Fn(E) + Send + Sync>>, event: E) {
    if let Some(cb) = callback {
        cb(event);
    }
}

/// 将下载器进度事件映射并转发到上层 Loader 进度回调。
pub(super) fn wrap_download_cb<E: 'static>(
    callback: Option<&Arc<dyn Fn(E) + Send + Sync>>,
    map: fn(DownloadProgressEvent) -> E,
) -> Option<ProgressCallback> {
    callback.map(|cb| {
        let cb = Arc::clone(cb);
        Arc::new(move |event: DownloadProgressEvent| {
            cb(map(event));
        }) as ProgressCallback
    })
}

/// 将 Processor 执行进度事件映射并转发到上层 Loader 进度回调。
pub(super) fn wrap_processor_cb<E: 'static>(
    callback: Option<&Arc<dyn Fn(E) + Send + Sync>>,
    map: fn(ProcessorEvent) -> E,
) -> Option<ProcessorProgressCallback> {
    callback.map(|cb| {
        let cb = Arc::clone(cb);
        Arc::new(move |event: ProcessorEvent| {
            cb(map(event));
        }) as ProcessorProgressCallback
    })
}

/// 创建带有自动清理守卫的临时工作目录。
pub(super) async fn create_temp_work_dir(prefix: &str) -> Result<(PathBuf, TempWorkDirGuard)> {
    let work_dir = std::env::temp_dir().join(format!("{prefix}-{}", Uuid::new_v4().simple()));
    tokio::fs::create_dir_all(&work_dir)
        .await
        .map_err(|source| CoreError::io(&work_dir, source))?;
    let guard = TempWorkDirGuard(work_dir.clone());
    Ok((work_dir, guard))
}

/// 将 Loader 安装器 JAR 下载到临时工作目录下的 `installer.jar`。
pub(super) async fn download_installer_jar(
    downloader: &Downloader,
    installer_url: String,
    work_dir: &Path,
    cancel: &CancellationToken,
    dl_cb: Option<ProgressCallback>,
) -> Result<PathBuf> {
    let installer_jar_path = work_dir.join("installer.jar");
    let task = DownloadTask::new(ResourceKind::Library, installer_url, &installer_jar_path);
    downloader
        .download_file(&task, cancel.clone(), dl_cb)
        .await?;
    Ok(installer_jar_path)
}

/// Loader 版本元数据落盘与实例绑定请求参数。
pub(super) struct FinalizeMetadataRequest<'a> {
    pub(super) shared_dir: &'a Path,
    pub(super) mc_version: &'a str,
    pub(super) loader_version: &'a str,
    pub(super) custom_version_id: Option<&'a str>,
    pub(super) bind_instance: Option<&'a InstanceBinding>,
    pub(super) kind: LoaderKind,
    pub(super) loader_label: &'a str,
}

/// 异步校验、原子写入 Loader 版本元数据 JSON 并可选绑定至目标独立实例。
pub(super) async fn finalize_loader_metadata<F>(
    mut version_meta: VersionMetadata,
    req: FinalizeMetadataRequest<'_>,
    on_writing: F,
) -> Result<(String, PathBuf, Option<InstanceRecord>)>
where
    F: FnOnce(&str),
{
    let version_id = prepare_version_metadata(
        &mut version_meta,
        req.mc_version,
        req.custom_version_id,
        req.loader_label,
    )?;
    on_writing(&version_id);
    let version_json_path =
        write_version_metadata_atomic(req.shared_dir, &version_id, &version_meta, req.loader_label)
            .await?;
    let instance =
        bind_instance_loader(req.bind_instance, req.kind, req.loader_version, &version_id).await?;
    Ok((version_id, version_json_path, instance))
}

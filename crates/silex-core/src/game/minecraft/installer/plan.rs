//! Minecraft 原版安装任务构建、版本校验与安装报告汇总辅助函数。

use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::error::{CoreError, Result};
use crate::minecraft::installer::types::{InstallEvent, InstallProgressCallback, InstallReport};
use crate::minecraft::manifest::VersionEntry;
use crate::minecraft::version::VersionMetadata;
use crate::net::{
    DownloadOutcome, DownloadProgressEvent, DownloadTask, ExpectedHash, ProgressCallback,
    ResourceKind,
};

/// 内部聚合结构：待执行的安装元数据摘录。
pub(super) struct PreparedInstallMeta {
    pub(super) client_jar_path: Option<PathBuf>,
    pub(super) asset_index_id: Option<String>,
    pub(super) is_virtual_assets: bool,
    pub(super) map_to_resources: bool,
}

/// 校验版本 ID 不含路径穿越、盘符冒号或控制字符。
pub(super) fn validate_version_id(version_id: &str) -> Result<()> {
    let trimmed = version_id.trim();
    if trimmed.is_empty()
        || trimmed != version_id
        || trimmed == "."
        || trimmed == ".."
        || trimmed.contains('/')
        || trimmed.contains('\\')
        || trimmed.contains("..")
        || trimmed.contains(':')
        || trimmed.contains('\0')
    {
        return Err(CoreError::InvalidMetadata {
            detail: format!("unsafe minecraft version id '{version_id}'"),
        });
    }
    Ok(())
}

/// 构建目标版本 `<version>.json` 的落盘路径与下载任务。
pub(super) fn build_version_metadata_task(
    entry: &VersionEntry,
    minecraft_dir: &Path,
) -> (PathBuf, DownloadTask) {
    let version_json_path = minecraft_dir
        .join("versions")
        .join(&entry.id)
        .join(format!("{}.json", entry.id));

    let mut task = DownloadTask::new(
        ResourceKind::VersionMetadata,
        entry.url.clone(),
        version_json_path.clone(),
    );
    if let Some(sha1) = entry.sha1.as_deref().filter(|s| !s.is_empty()) {
        task = task.with_hash(ExpectedHash::sha1(sha1));
    }
    (version_json_path, task)
}

/// 构建客户端本体 `<version>.jar` 的下载任务（若版本元数据声明了有效客户端工件）。
///
/// 始终使用经 `validate_version_id` 校验的 `version_id` 构造落盘路径，避免远程 `metadata.id` 注入路径穿越。
pub(super) fn build_client_jar_task(
    version_id: &str,
    metadata: &VersionMetadata,
    minecraft_dir: &Path,
) -> Option<(PathBuf, DownloadTask)> {
    let client_artifact = metadata.downloads.as_ref()?.client.as_ref()?;
    let url = client_artifact.url.as_deref().filter(|u| !u.is_empty())?;

    let jar_path = minecraft_dir
        .join("versions")
        .join(version_id)
        .join(format!("{version_id}.jar"));
    let mut task = DownloadTask::new(ResourceKind::ClientData, url.to_owned(), jar_path.clone());
    if let Some(size) = client_artifact.size {
        task = task.with_size(size);
    }
    if let Some(sha1) = client_artifact.sha1.as_deref().filter(|s| !s.is_empty()) {
        task = task.with_hash(ExpectedHash::sha1(sha1));
    }
    Some((jar_path, task))
}

/// 汇总批量下载结果生成 [`InstallReport`]。
pub(super) fn build_install_report(
    version_id: String,
    version_json_path: PathBuf,
    prepared: PreparedInstallMeta,
    outcomes: &[DownloadOutcome],
) -> InstallReport {
    let mut downloaded_files = 0usize;
    let mut skipped_files = 0usize;
    let mut downloaded_bytes = 0u64;
    let mut skipped_bytes = 0u64;

    for outcome in outcomes {
        if outcome.skipped {
            skipped_files += 1;
            skipped_bytes = skipped_bytes.saturating_add(outcome.bytes);
        } else {
            downloaded_files += 1;
            downloaded_bytes = downloaded_bytes.saturating_add(outcome.bytes);
        }
    }

    InstallReport {
        version_id,
        version_json_path,
        client_jar_path: prepared.client_jar_path,
        total_files: outcomes.len(),
        downloaded_files,
        skipped_files,
        downloaded_bytes,
        skipped_bytes,
        asset_index_id: prepared.asset_index_id,
        is_virtual_assets: prepared.is_virtual_assets,
        map_to_resources: prepared.map_to_resources,
        instance: None,
    }
}

/// 安全派发安装阶段事件。
pub(super) fn emit_install_event(callback: Option<&InstallProgressCallback>, event: InstallEvent) {
    if let Some(cb) = callback {
        cb(event);
    }
}

/// 将 [`InstallProgressCallback`] 适配为底层 [`ProgressCallback`]。
pub(super) fn wrap_download_progress(
    callback: Option<&InstallProgressCallback>,
) -> Option<ProgressCallback> {
    callback.map(|cb| {
        let cb = Arc::clone(cb);
        Arc::new(move |event: DownloadProgressEvent| {
            cb(InstallEvent::DownloadProgress(event));
        }) as ProgressCallback
    })
}

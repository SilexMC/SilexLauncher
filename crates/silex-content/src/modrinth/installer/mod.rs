//! Modrinth 资源下载入库、硬链接安装、前置依赖解析与写时复制更新。

mod deps;
mod download;
mod types;
mod update;

use std::collections::{HashMap, HashSet};
use std::path::Path;

use tokio_util::sync::CancellationToken;

use crate::error::{ContentError, Result};
use crate::modrinth::client::ModrinthClient;
use crate::modrinth::installer::deps::resolve_required_dependencies;
pub(crate) use crate::modrinth::installer::download::{
    ExpectedDownload, download_url_to_temp_verified, download_url_to_temp_verified_with_progress,
};
use crate::modrinth::model::{HashAlgorithmKind, ProjectVersion, VersionFile};
use crate::store::link::remove_file_forcing_writable;
use crate::store::manager::{ResourceManager, validate_file_name};
use crate::store::model::{IndexedBlob, ResourceKind};

pub use types::{
    BatchUpdateReport, DependencyPlan, InstallTarget, InstalledModrinthItem,
    ModrinthInstallOptions, ModrinthInstallProgress, ModrinthInstallReport,
    ResourceUpdateCandidate, UpdateDependencyPlan, UpdateDependencyRequirement,
    UpdatedResourceItem,
};

/// 单个内容下载临时目录名（位于 `resources/blobs/.tmp` 下）。
const TEMP_SUBDIR: &str = ".tmp";

/// Modrinth 资源安装与更新编排器。
#[derive(Debug, Clone)]
pub struct ModrinthInstaller {
    client: ModrinthClient,
    resources: ResourceManager,
}

impl ModrinthInstaller {
    /// 使用 Modrinth API 客户端与全局资源管理器构造安装器。
    pub fn new(client: ModrinthClient, resources: ResourceManager) -> Self {
        Self { client, resources }
    }

    /// 返回内部 Modrinth API 客户端引用。
    pub fn client(&self) -> &ModrinthClient {
        &self.client
    }

    /// 返回内部全局资源管理器引用。
    pub fn resources(&self) -> &ResourceManager {
        &self.resources
    }

    /// 预解析指定版本所需的 `required` 前置依赖（不执行下载与落盘）。
    pub async fn plan_dependencies(
        &self,
        version: &ProjectVersion,
        target: &InstallTarget,
        options: &ModrinthInstallOptions,
        cancel: CancellationToken,
    ) -> Result<DependencyPlan> {
        let existing = self
            .collect_existing_project_ids(target, options, &cancel)
            .await?;
        resolve_required_dependencies(&self.client, version, &existing, options, cancel).await
    }

    /// 下载并安装指定 Modrinth 版本及其 `required` 前置依赖到目标实例或存档数据包目录。
    pub async fn install_version(
        &self,
        version: &ProjectVersion,
        target: &InstallTarget,
        options: &ModrinthInstallOptions,
        cancel: CancellationToken,
    ) -> Result<ModrinthInstallReport> {
        self.install_version_with_progress(version, target, options, cancel, |_| {})
            .await
    }

    /// 下载并安装指定 Modrinth 版本及其 `required` 前置依赖，并通过回调实时上报安装进度。
    pub async fn install_version_with_progress<F>(
        &self,
        version: &ProjectVersion,
        target: &InstallTarget,
        options: &ModrinthInstallOptions,
        cancel: CancellationToken,
        on_progress: F,
    ) -> Result<ModrinthInstallReport>
    where
        F: Fn(ModrinthInstallProgress) + Send + Sync,
    {
        let root_file = version
            .primary_file()
            .ok_or_else(|| ContentError::InvalidMetadata {
                detail: format!(
                    "modrinth version '{}' has no downloadable files",
                    version.id
                ),
            })?;
        let root_target_name = options
            .root_file_name
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(&root_file.filename);
        target.relative_path_for_file(root_target_name)?;

        on_progress(ModrinthInstallProgress::ResolvingDependencies);
        let plan = self
            .plan_dependencies(version, target, options, cancel.clone())
            .await?;

        let total_files = plan.dependencies.len().saturating_add(1);
        let total_bytes = plan
            .dependencies
            .iter()
            .filter_map(|v| v.primary_file().map(|f| f.size))
            .fold(
                plan.root.primary_file().map_or(0u64, |f| f.size),
                u64::saturating_add,
            );
        on_progress(ModrinthInstallProgress::Planned {
            total_files,
            total_bytes,
        });

        let mut installed_deps = Vec::with_capacity(plan.dependencies.len());
        for dep_ver in &plan.dependencies {
            let item = self
                .install_single_version(dep_ver, target, None, true, cancel.clone(), &on_progress)
                .await?;
            installed_deps.push(item);
        }

        let root_item = self
            .install_single_version(
                &plan.root,
                target,
                Some(root_target_name),
                false,
                cancel,
                &on_progress,
            )
            .await?;

        Ok(ModrinthInstallReport {
            root: root_item,
            dependencies: installed_deps,
            skipped_existing_projects: plan.skipped_existing_projects,
        })
    }

    /// 下载单个 [`VersionFile`] 至全局 `resources/blobs/` 并登记索引（已存在同 SHA-512 则秒跳过）。
    pub async fn download_file_to_blob(
        &self,
        file: &VersionFile,
        hint_kind: ResourceKind,
        modrinth: Option<(&str, &str)>,
        cancel: CancellationToken,
    ) -> Result<(IndexedBlob, bool)> {
        self.download_file_to_blob_with_progress(file, hint_kind, modrinth, cancel, None)
            .await
    }

    async fn download_file_to_blob_with_progress(
        &self,
        file: &VersionFile,
        hint_kind: ResourceKind,
        modrinth: Option<(&str, &str)>,
        cancel: CancellationToken,
        on_progress: Option<&(dyn Fn(u64, Option<u64>) + Send + Sync)>,
    ) -> Result<(IndexedBlob, bool)> {
        validate_file_name(&file.filename)?;
        let expected_sha512 = file.hashes.sha512.trim().to_ascii_lowercase();
        let expected_sha1 = file.hashes.sha1.trim().to_ascii_lowercase();

        if !expected_sha512.is_empty()
            && let Some(existing) = self
                .resources
                .index()
                .get_blob_by_sha512(&expected_sha512)?
            && self.resources.blobs().contains(&existing.hashes.sha256)?
        {
            if let Some((pid, vid)) = modrinth {
                self.resources.index().update_modrinth_cache(
                    &existing.hashes.sha256,
                    Some(pid),
                    Some(vid),
                )?;
                let refreshed = self
                    .resources
                    .index()
                    .get_blob_by_sha256(&existing.hashes.sha256)?
                    .unwrap_or(existing);
                return Ok((refreshed, true));
            }
            return Ok((existing, true));
        }

        let temp_dir = self.resources.blobs().blobs_dir().join(TEMP_SUBDIR);
        let candidates = self
            .client
            .mirror_provider()
            .and_then(|m| {
                m.resolve_candidates(silex_core::net::ResourceKind::CommunityCdn, &file.url)
                    .ok()
            })
            .filter(|list| !list.is_empty())
            .unwrap_or_else(|| vec![file.url.clone()]);
        let expected = ExpectedDownload {
            sha512: (!expected_sha512.is_empty()).then_some(expected_sha512.as_str()),
            sha1: (!expected_sha1.is_empty()).then_some(expected_sha1.as_str()),
            size: (file.size > 0).then_some(file.size),
        };
        let mut temp_path = None;
        let mut last_err = None;
        for url in &candidates {
            match download_url_to_temp_verified_with_progress(
                self.client.http_client(),
                url,
                &temp_dir,
                expected,
                &cancel,
                on_progress,
            )
            .await
            {
                Ok(path) => {
                    temp_path = Some(path);
                    break;
                }
                Err(err) if err.is_cancelled() => return Err(err),
                Err(err) => {
                    tracing::warn!(%err, %url, "modrinth cdn download attempt failed, trying fallback");
                    last_err = Some(err);
                }
            }
        }
        let temp_path = match temp_path {
            Some(path) => path,
            None => {
                return Err(last_err.unwrap_or_else(|| ContentError::ModrinthApi {
                    status: None,
                    url: file.url.clone(),
                    detail: "no download candidates available".to_owned(),
                }));
            }
        };

        let stored_res = self.resources.blobs().put_file(&temp_path);
        let _ = remove_file_forcing_writable(&temp_path);
        let stored = stored_res?;

        let indexed = self.resources.register_stored_blob(
            &stored,
            Path::new(&file.filename),
            Some(hint_kind),
            modrinth,
        )?;
        Ok((indexed, stored.deduplicated))
    }

    pub(super) async fn install_single_version<F>(
        &self,
        version: &ProjectVersion,
        target: &InstallTarget,
        override_file_name: Option<&str>,
        is_dependency: bool,
        cancel: CancellationToken,
        on_progress: &F,
    ) -> Result<InstalledModrinthItem>
    where
        F: Fn(ModrinthInstallProgress) + Send + Sync,
    {
        let file = version
            .primary_file()
            .ok_or_else(|| ContentError::InvalidMetadata {
                detail: format!(
                    "modrinth version '{}' has no downloadable files",
                    version.id
                ),
            })?;
        let target_file_name = override_file_name
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(&file.filename);
        let rel_path = target.relative_path_for_file(target_file_name)?;
        let file_name_owned = target_file_name.to_owned();
        on_progress(ModrinthInstallProgress::FileStarted {
            file_name: file_name_owned.clone(),
            total_bytes: (file.size > 0).then_some(file.size),
        });
        let progress_cb = |downloaded_bytes: u64, total_bytes: Option<u64>| {
            on_progress(ModrinthInstallProgress::FileProgress {
                file_name: file_name_owned.clone(),
                downloaded_bytes,
                total_bytes,
            });
        };
        let (indexed, deduplicated) = self
            .download_file_to_blob_with_progress(
                file,
                target.resource_kind(),
                Some((&version.project_id, &version.id)),
                cancel,
                Some(&progress_cb),
            )
            .await?;

        let reference = self.resources.link_blob_to_relative_path(
            target.instance_id(),
            &indexed.hashes.sha256,
            &rel_path,
            target.resource_kind(),
        )?;

        let bytes = if file.size > 0 {
            file.size
        } else {
            indexed.hashes.size
        };
        on_progress(ModrinthInstallProgress::FileCompleted {
            file_name: target_file_name.to_owned(),
            bytes,
            deduplicated,
        });

        Ok(InstalledModrinthItem {
            project_id: version.project_id.clone(),
            version_id: version.id.clone(),
            file_name: target_file_name.to_owned(),
            reference,
            deduplicated,
            is_dependency,
        })
    }

    /// 收集目标实例中已存在的 Modrinth 项目 ID（必要时对缺失映射的本地文件按 SHA-512 反查）。
    async fn collect_existing_project_ids(
        &self,
        target: &InstallTarget,
        options: &ModrinthInstallOptions,
        cancel: &CancellationToken,
    ) -> Result<HashSet<String>> {
        let kind_filter = match target {
            InstallTarget::InstanceDir { kind, .. } => Some(*kind),
            InstallTarget::WorldDataPack { .. } => Some(ResourceKind::DataPack),
        };
        self.collect_existing_project_ids_for_instance(
            target.instance_id(),
            kind_filter,
            options.lookup_existing_hashes_online,
            cancel,
        )
        .await
    }

    /// 收集指定实例（可选按类别过滤）已安装的 Modrinth 项目 ID 集合。
    pub(super) async fn collect_existing_project_ids_for_instance(
        &self,
        instance_id: &str,
        kind_filter: Option<ResourceKind>,
        lookup_existing_hashes_online: bool,
        cancel: &CancellationToken,
    ) -> Result<HashSet<String>> {
        let views = self
            .resources
            .list_instance_resources(instance_id, kind_filter)?;
        let mut projects = HashSet::new();
        let mut unknown_hashes = Vec::new();
        let mut hash_to_sha256 = HashMap::new();

        for view in views {
            if let Some(blob) = view.blob {
                if let Some(pid) = blob
                    .modrinth_project_id
                    .as_deref()
                    .filter(|s| !s.is_empty())
                {
                    projects.insert(pid.to_owned());
                } else if lookup_existing_hashes_online && !blob.hashes.sha512.is_empty() {
                    unknown_hashes.push(blob.hashes.sha512.clone());
                    hash_to_sha256.insert(blob.hashes.sha512, blob.hashes.sha256);
                }
            }
        }

        if lookup_existing_hashes_online && !unknown_hashes.is_empty() {
            let found = self
                .client
                .get_versions_by_hashes(&unknown_hashes, HashAlgorithmKind::Sha512, cancel.clone())
                .await?;
            for (sha512, ver) in found {
                if !ver.project_id.is_empty() {
                    projects.insert(ver.project_id.clone());
                    if let Some(sha256) = hash_to_sha256.get(&sha512) {
                        let _ = self.resources.index().update_modrinth_cache(
                            sha256,
                            Some(&ver.project_id),
                            Some(&ver.id),
                        );
                    }
                }
            }
        }

        Ok(projects)
    }
}

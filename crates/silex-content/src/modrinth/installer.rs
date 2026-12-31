//! Modrinth 资源下载入库、硬链接安装、前置依赖解析与写时复制更新。

mod deps;
mod download;
mod types;
mod update;

use std::collections::{HashMap, HashSet};

use tokio_util::sync::CancellationToken;

use crate::error::{ContentError, Result};
use crate::modrinth::client::ModrinthClient;
use crate::modrinth::installer::deps::{ResolvedDependencies, resolve_required_dependencies};
pub(crate) use crate::modrinth::installer::download::{
    ExpectedDownload, download_url_to_temp_verified,
};
use crate::modrinth::model::{HashAlgorithmKind, ProjectVersion};
use crate::store::{ResourceKind, ResourceManager};

pub use types::{
    DependencyPlan, InstallTarget, InstalledModrinthItem, ModrinthInstallOptions,
    ModrinthInstallProgress, ModrinthInstallReport, ResourceUpdateCandidate, UpdateDependencyPlan,
    UpdateDependencyRequirement, UpdatedResourceItem,
};

/// 单版本安装的附加选项。
pub(super) struct SingleVersionInstallOptions<'a> {
    pub override_file_name: Option<&'a str>,
    pub is_dependency: bool,
}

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

    /// 预解析指定版本所需的 `required` 前置依赖（不执行下载与落盘）。
    async fn plan_dependencies(
        &self,
        version: &ProjectVersion,
        target: &InstallTarget,
        options: &ModrinthInstallOptions,
        cancel: &CancellationToken,
    ) -> Result<ResolvedDependencies> {
        let existing = self
            .collect_existing_project_ids(target, options, cancel)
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
            .plan_dependencies(version, target, options, &cancel)
            .await?;

        let total_files = plan.dependencies.len().saturating_add(1);
        let total_bytes = plan
            .dependencies
            .iter()
            .filter_map(|v| v.primary_file().map(|f| f.size))
            .fold(root_file.size, u64::saturating_add);
        on_progress(ModrinthInstallProgress::Planned {
            total_files,
            total_bytes,
        });

        let mut installed_deps = Vec::with_capacity(plan.dependencies.len());
        for dep_ver in &plan.dependencies {
            let item = self
                .install_single_version(
                    dep_ver,
                    target,
                    SingleVersionInstallOptions {
                        override_file_name: None,
                        is_dependency: true,
                    },
                    &cancel,
                    &on_progress,
                )
                .await?;
            installed_deps.push(item);
        }

        let root_item = self
            .install_single_version(
                version,
                target,
                SingleVersionInstallOptions {
                    override_file_name: Some(root_target_name),
                    is_dependency: false,
                },
                &cancel,
                &on_progress,
            )
            .await?;

        Ok(ModrinthInstallReport {
            root: root_item,
            dependencies: installed_deps,
            skipped_existing_projects: plan.skipped_existing_projects,
        })
    }

    pub(super) async fn install_single_version<F>(
        &self,
        version: &ProjectVersion,
        target: &InstallTarget,
        opts: SingleVersionInstallOptions<'_>,
        cancel: &CancellationToken,
        on_progress: &F,
    ) -> Result<InstalledModrinthItem>
    where
        F: Fn(ModrinthInstallProgress) + Send + Sync,
    {
        let SingleVersionInstallOptions {
            override_file_name,
            is_dependency,
        } = opts;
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

        let resources = self.resources.clone();
        let instance_id = target.instance_id().to_owned();
        let blob_sha256 = indexed.hashes.sha256.clone();
        let kind = target.resource_kind();
        let reference = tokio::task::spawn_blocking(move || {
            resources.link_blob_to_relative_path(&instance_id, &blob_sha256, &rel_path, kind)
        })
        .await
        .map_err(|err| ContentError::InvalidMetadata {
            detail: format!("blocking link blob task failed: {err}"),
        })??;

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
        let resources = self.resources.clone();
        let instance_id_owned = instance_id.to_owned();
        let views = tokio::task::spawn_blocking(move || {
            resources.list_instance_resources(&instance_id_owned, kind_filter)
        })
        .await
        .map_err(|err| ContentError::InvalidMetadata {
            detail: format!("blocking list instance resources task failed: {err}"),
        })??;
        let mut projects = HashSet::new();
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
                    hash_to_sha256.insert(blob.hashes.sha512, blob.hashes.sha256);
                }
            }
        }

        if lookup_existing_hashes_online && !hash_to_sha256.is_empty() {
            let unknown_hashes: Vec<&str> = hash_to_sha256.keys().map(String::as_str).collect();
            let found = self
                .client
                .get_versions_by_hashes_ref(&unknown_hashes, HashAlgorithmKind::Sha512, cancel)
                .await?;
            let mut cache_updates = Vec::new();
            for (sha512, ver) in found {
                if !ver.project_id.is_empty() {
                    if let Some(sha256) = hash_to_sha256.get(&sha512) {
                        cache_updates.push((sha256.clone(), ver.project_id.clone(), ver.id));
                    }
                    projects.insert(ver.project_id);
                }
            }
            if !cache_updates.is_empty() {
                let resources = self.resources.clone();
                if let Err(err) = tokio::task::spawn_blocking(move || {
                    for (sha256, pid, vid) in cache_updates {
                        if let Err(update_err) =
                            resources
                                .index()
                                .update_modrinth_cache(&sha256, Some(&pid), Some(&vid))
                        {
                            tracing::warn!(
                                %sha256,
                                project_id = %pid,
                                error = %update_err,
                                "更新 Modrinth 资源索引缓存失败"
                            );
                        }
                    }
                })
                .await
                {
                    tracing::warn!(error = %err, "后台更新 Modrinth 资源索引缓存任务失败");
                }
            }
        }

        Ok(projects)
    }
}

//! Modrinth 实例资源批量更新检查、更新前依赖预检与写时复制（CoW）安全替换。

use std::borrow::Cow;

use tokio_util::sync::CancellationToken;

use crate::error::{ContentError, Result};
use crate::modrinth::installer::ModrinthInstaller;
use crate::modrinth::installer::deps::resolve_required_dependencies;
use crate::modrinth::installer::types::{
    InstallTarget, InstalledModrinthItem, ModrinthInstallOptions, ResourceUpdateCandidate,
    UpdateDependencyPlan, UpdateDependencyRequirement, UpdatedResourceItem,
};
use crate::modrinth::model::HashAlgorithmKind;
use crate::store::{
    DISABLED_SUFFIX, ResourceKind, is_disabled_path, unlink_resource, validate_file_name,
};

impl ModrinthInstaller {
    /// 检查指定实例已登记资源在目标游戏版本与加载器下的可更新项。
    pub async fn check_instance_updates(
        &self,
        instance_id: &str,
        kind: Option<ResourceKind>,
        game_version: &str,
        loader: Option<&str>,
        cancel: CancellationToken,
    ) -> Result<Vec<ResourceUpdateCandidate>> {
        let resources = self.resources.clone();
        let instance_id_owned = instance_id.to_owned();
        let views = tokio::task::spawn_blocking(move || {
            resources.list_instance_resources(&instance_id_owned, kind)
        })
        .await
        .map_err(|err| ContentError::InvalidMetadata {
            detail: format!("blocking list instance resources task failed: {err}"),
        })??;
        let mut candidates_input = Vec::new();

        for view in views {
            if let Some(blob) = view.blob
                && !blob.hashes.sha512.is_empty()
            {
                candidates_input.push((view.reference, blob));
            }
        }

        if candidates_input.is_empty() {
            return Ok(Vec::new());
        }

        let hashes: Vec<&str> = candidates_input
            .iter()
            .map(|(_, blob)| blob.hashes.sha512.as_str())
            .collect();
        let loaders: Vec<&str> = loader.into_iter().collect();
        let game_versions = [game_version];
        let latest_map = self
            .client
            .get_latest_versions_by_hashes_ref(
                &hashes,
                HashAlgorithmKind::Sha512,
                &loaders,
                &game_versions,
                &cancel,
            )
            .await?;

        let mut updates = Vec::new();
        for (reference, blob) in candidates_input {
            let key = blob.hashes.sha512.to_ascii_lowercase();
            let Some(latest_version) = latest_map.get(&key) else {
                continue;
            };
            let Some(latest_file) = latest_version.primary_file() else {
                continue;
            };
            let latest_sha512 = latest_file.hashes.sha512.trim().to_ascii_lowercase();
            if latest_sha512.is_empty() || latest_sha512 == key {
                continue;
            }
            updates.push(ResourceUpdateCandidate {
                reference,
                current_blob: blob,
                latest_version: latest_version.clone(),
                latest_file: latest_file.clone(),
            });
        }

        Ok(updates)
    }

    /// 对单个更新候选执行写时复制（CoW）安全更新，不污染共享同一旧 blob 的其他实例。
    ///
    /// 若原文件处于 `.disabled` 禁用状态，更新后的新挂载路径会保留 `.disabled` 后缀。
    pub async fn apply_update(
        &self,
        candidate: &ResourceUpdateCandidate,
        cancel: CancellationToken,
    ) -> Result<UpdatedResourceItem> {
        validate_file_name(&candidate.latest_file.filename)?;

        let old_rel = candidate.reference.relative_path.as_str();
        let instance_id = candidate.reference.instance_id.as_str();
        let _instance_guard = self.lock_instance(instance_id, &cancel).await?;
        let kind = candidate.reference.kind;
        let was_disabled = !candidate.reference.enabled || is_disabled_path(old_rel.as_ref());

        // 1. 下载新版本写入全新的只读 blob（严禁原地修改旧 blob）
        let (new_blob, deduplicated) = self
            .download_file_to_blob(
                &candidate.latest_file,
                kind,
                Some((
                    &candidate.latest_version.project_id,
                    &candidate.latest_version.id,
                )),
                cancel,
            )
            .await?;

        // 2. 确定新挂载相对路径并保留禁用后缀
        let parent_dir = old_rel
            .rsplit_once('/')
            .map(|(dir, _)| dir)
            .ok_or_else(|| ContentError::InvalidMetadata {
                detail: format!("invalid instance relative path for update: {old_rel}"),
            })?;
        let new_file_name = if was_disabled {
            Cow::Owned(format!(
                "{}{DISABLED_SUFFIX}",
                candidate.latest_file.filename
            ))
        } else {
            Cow::Borrowed(candidate.latest_file.filename.as_str())
        };
        let new_rel = format!("{parent_dir}/{new_file_name}");

        // 3. 安全解除旧硬链接、硬链接新 blob 并同步 SQLite 索引（在阻塞线程池执行）
        let resources = self.resources.clone();
        let instance_id_owned = instance_id.to_owned();
        let old_rel_owned = old_rel.to_owned();
        let old_blob_sha256 = candidate.current_blob.hashes.sha256.clone();
        let new_blob_sha256 = new_blob.hashes.sha256.clone();
        let new_reference = tokio::task::spawn_blocking(move || {
            let inst = resources.instances().get(&instance_id_owned)?;
            let old_abs = inst.instance_dir.join(&old_rel_owned);
            let old_blob_path = resources.blobs().get_path(&old_blob_sha256)?;
            unlink_resource(&old_abs, old_blob_path.as_deref())?;

            let new_reference = resources.link_blob_to_relative_path(
                &instance_id_owned,
                &new_blob_sha256,
                &new_rel,
                kind,
            )?;
            if new_rel != old_rel_owned {
                resources
                    .index()
                    .remove_instance_resource(&instance_id_owned, &old_rel_owned)?;
            }
            Ok::<_, ContentError>(new_reference)
        })
        .await
        .map_err(|err| ContentError::InvalidMetadata {
            detail: format!("blocking apply update task failed: {err}"),
        })??;

        Ok(UpdatedResourceItem {
            old_relative_path: old_rel.to_owned(),
            new_reference,
            project_id: candidate.latest_version.project_id.clone(),
            new_version_id: candidate.latest_version.id.clone(),
            deduplicated,
        })
    }

    /// 预检本次批量更新候选在目标游戏版本与加载器下新增的 `required` 前置依赖清单（去重）。
    ///
    /// 会结合实例当前已安装的 `project_id` 集合以及所有待更新候选自身项目 ID，
    /// 跳过已安装依赖，仅返回需新下载补装的必需前置依赖。
    pub async fn plan_update_dependencies(
        &self,
        instance_id: &str,
        candidates: &[ResourceUpdateCandidate],
        game_version: &str,
        loader: Option<&str>,
        cancel: CancellationToken,
    ) -> Result<UpdateDependencyPlan> {
        if candidates.is_empty() {
            return Ok(UpdateDependencyPlan::default());
        }

        let mut existing_projects = self
            .collect_existing_project_ids_for_instance(instance_id, None, true, &cancel)
            .await?;
        for cand in candidates {
            if !cand.latest_version.project_id.trim().is_empty() {
                existing_projects.insert(cand.latest_version.project_id.clone());
            }
            if let Some(pid) = cand
                .current_blob
                .modrinth_project_id
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                existing_projects.insert(pid.to_owned());
            }
        }

        let options = ModrinthInstallOptions {
            game_version: Some(game_version.to_owned()),
            loader: loader.map(str::to_owned),
            resolve_required_dependencies: true,
            lookup_existing_hashes_online: false,
            root_file_name: None,
        };

        let mut missing_dependencies: Vec<UpdateDependencyRequirement> = Vec::new();
        let mut skipped_existing_projects: Vec<String> = Vec::new();

        for cand in candidates {
            let plan = resolve_required_dependencies(
                &self.client,
                &cand.latest_version,
                &existing_projects,
                &options,
                &cancel,
            )
            .await?;

            for skipped_pid in plan.skipped_existing_projects {
                if !skipped_existing_projects.contains(&skipped_pid) {
                    skipped_existing_projects.push(skipped_pid);
                }
            }

            let source_project = cand.latest_version.project_id.as_str();
            let dep_kind = if cand.reference.kind.instance_subdir().is_some() {
                cand.reference.kind
            } else {
                ResourceKind::Mod
            };

            for dep_ver in plan.dependencies {
                if let Some(existing) = missing_dependencies
                    .iter_mut()
                    .find(|req| req.version.project_id == dep_ver.project_id)
                {
                    if !existing
                        .required_by_projects
                        .iter()
                        .any(|p| p == source_project)
                    {
                        existing
                            .required_by_projects
                            .push(source_project.to_owned());
                    }
                } else {
                    missing_dependencies.push(UpdateDependencyRequirement {
                        version: dep_ver,
                        required_by_projects: vec![source_project.to_owned()],
                        kind: dep_kind,
                    });
                }
            }
        }

        Ok(UpdateDependencyPlan {
            missing_dependencies,
            skipped_existing_projects,
        })
    }

    /// 按预检计划下载并安装批量更新所需的新增 `required` 前置依赖。
    pub async fn install_update_dependencies(
        &self,
        instance_id: &str,
        plan: &UpdateDependencyPlan,
        cancel: CancellationToken,
    ) -> Result<Vec<InstalledModrinthItem>> {
        if plan.missing_dependencies.is_empty() {
            return Ok(Vec::new());
        }
        let _instance_guard = self.lock_instance(instance_id, &cancel).await?;
        let resources = self.resources.clone();
        let instance_id_owned = instance_id.to_owned();
        if let Err(err) = tokio::task::spawn_blocking(move || {
            if let Err(sync_err) = resources.sync_instance(&instance_id_owned) {
                tracing::warn!(
                    instance_id = %instance_id_owned,
                    error = %sync_err,
                    "补装更新前置依赖前同步实例目录失败，继续基于已有索引检查"
                );
            }
        })
        .await
        {
            tracing::warn!(error = %err, "后台同步实例目录任务失败");
        }

        let mut installed = Vec::with_capacity(plan.missing_dependencies.len());
        let noop = |_| {};
        for req in &plan.missing_dependencies {
            let kind = if req.kind.instance_subdir().is_some() {
                req.kind
            } else {
                ResourceKind::Mod
            };
            let target = InstallTarget::InstanceDir {
                instance_id: instance_id.to_owned(),
                kind,
            };
            let outcome = self
                .install_single_version(
                    &req.version,
                    &target,
                    super::SingleVersionInstallOptions {
                        override_file_name: None,
                        is_dependency: true,
                    },
                    &cancel,
                    &noop,
                )
                .await?;
            if !outcome.reused_existing {
                installed.push(outcome.item);
            }
        }
        Ok(installed)
    }
}

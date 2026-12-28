//! Modrinth 实例资源批量更新检查、更新前依赖预检与写时复制（CoW）安全替换。

use std::collections::{HashMap, HashSet};

use tokio_util::sync::CancellationToken;

use crate::error::{ContentError, Result};
use crate::modrinth::installer::ModrinthInstaller;
use crate::modrinth::installer::deps::resolve_required_dependencies;
use crate::modrinth::installer::types::{
    BatchUpdateReport, InstallTarget, InstalledModrinthItem, ModrinthInstallOptions,
    ResourceUpdateCandidate, UpdateDependencyPlan, UpdateDependencyRequirement,
    UpdatedResourceItem,
};
use crate::modrinth::model::{HashAlgorithmKind, LatestVersionsRequest};
use crate::store::link::{DISABLED_SUFFIX, is_disabled_path, unlink_resource};
use crate::store::manager::validate_file_name;
use crate::store::model::ResourceKind;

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
        let views = self.resources.list_instance_resources(instance_id, kind)?;
        let mut hashes = Vec::new();
        let mut candidates_input = Vec::new();

        for view in views {
            if let Some(blob) = view.blob
                && !blob.hashes.sha512.is_empty()
            {
                hashes.push(blob.hashes.sha512.clone());
                candidates_input.push((view.reference, blob));
            }
        }

        if hashes.is_empty() {
            return Ok(Vec::new());
        }

        let latest_map = self
            .client
            .get_latest_versions_by_hashes(
                &LatestVersionsRequest {
                    hashes,
                    algorithm: HashAlgorithmKind::Sha512,
                    loaders: loader.map(str::to_owned).into_iter().collect(),
                    game_versions: vec![game_version.to_owned()],
                },
                cancel,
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

        let old_rel = candidate.reference.relative_path.clone();
        let instance_id = candidate.reference.instance_id.clone();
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
            format!("{}{DISABLED_SUFFIX}", candidate.latest_file.filename)
        } else {
            candidate.latest_file.filename.clone()
        };
        let new_rel = format!("{parent_dir}/{new_file_name}");

        // 3. 安全解除旧硬链接并恢复旧 blob 的只读保护
        let inst = self.resources.instances().get(&instance_id)?;
        let old_abs = inst.instance_dir.join(&old_rel);
        let old_blob_path = self
            .resources
            .blobs()
            .get_path(&candidate.current_blob.hashes.sha256)?;
        unlink_resource(&old_abs, old_blob_path.as_deref())?;

        // 4. 硬链接新 blob 至目标路径并同步索引（路径变更时移除旧引用行）
        let new_reference = self.resources.link_blob_to_relative_path(
            &instance_id,
            &new_blob.hashes.sha256,
            &new_rel,
            kind,
        )?;
        if new_rel != old_rel {
            self.resources
                .index()
                .remove_instance_resource(&instance_id, &old_rel)?;
        }

        Ok(UpdatedResourceItem {
            old_relative_path: old_rel,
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
        let mut planned_idx: HashMap<String, usize> = HashMap::new();
        let mut skipped_seen: HashSet<String> = HashSet::new();
        let mut skipped_existing_projects: Vec<String> = Vec::new();

        for cand in candidates {
            let plan = resolve_required_dependencies(
                &self.client,
                &cand.latest_version,
                &existing_projects,
                &options,
                cancel.clone(),
            )
            .await?;

            for skipped_pid in plan.skipped_existing_projects {
                if skipped_seen.insert(skipped_pid.clone()) {
                    skipped_existing_projects.push(skipped_pid);
                }
            }

            let source_project = cand.latest_version.project_id.clone();
            let dep_kind = if cand.reference.kind.instance_subdir().is_some() {
                cand.reference.kind
            } else {
                ResourceKind::Mod
            };

            for dep_ver in plan.dependencies {
                let dep_pid = dep_ver.project_id.clone();
                if let Some(&idx) = planned_idx.get(&dep_pid) {
                    if !missing_dependencies[idx]
                        .required_by_projects
                        .contains(&source_project)
                    {
                        missing_dependencies[idx]
                            .required_by_projects
                            .push(source_project.clone());
                    }
                } else {
                    let idx = missing_dependencies.len();
                    planned_idx.insert(dep_pid, idx);
                    missing_dependencies.push(UpdateDependencyRequirement {
                        version: dep_ver,
                        required_by_projects: vec![source_project.clone()],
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
            let item = self
                .install_single_version(&req.version, &target, None, true, cancel.clone(), &noop)
                .await?;
            installed.push(item);
        }
        Ok(installed)
    }

    /// 批量检查并立即更新指定实例内的全部可更新资源（含自动预检并补装新增 `required` 前置依赖）。
    pub async fn update_instance_resources(
        &self,
        instance_id: &str,
        kind: Option<ResourceKind>,
        game_version: &str,
        loader: Option<&str>,
        cancel: CancellationToken,
    ) -> Result<BatchUpdateReport> {
        let total = self
            .resources
            .list_instance_resources(instance_id, kind)?
            .len();
        let candidates = self
            .check_instance_updates(instance_id, kind, game_version, loader, cancel.clone())
            .await?;

        let dep_plan = self
            .plan_update_dependencies(
                instance_id,
                &candidates,
                game_version,
                loader,
                cancel.clone(),
            )
            .await?;
        let installed_dependencies = self
            .install_update_dependencies(instance_id, &dep_plan, cancel.clone())
            .await?;

        let mut updated = Vec::with_capacity(candidates.len());
        for candidate in &candidates {
            updated.push(self.apply_update(candidate, cancel.clone()).await?);
        }

        let up_to_date = total.saturating_sub(updated.len());
        Ok(BatchUpdateReport {
            checked: total,
            updated,
            installed_dependencies,
            up_to_date,
        })
    }
}

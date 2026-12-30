//! 实例资源快照创建、查询、删除与基于 CAS 的一键原子对账回滚。

use std::borrow::Cow;
use std::collections::HashMap;
use std::path::Path;

use crate::error::{ContentError, Result};
use crate::store::link::{DISABLED_SUFFIX, is_disabled_path, unlink_resource};
use crate::store::manager::{ResourceManager, RollbackReport};
use crate::store::model::{
    DEFAULT_MAX_SNAPSHOTS_PER_INSTANCE, InstanceSnapshot, InstanceSnapshotEntry, ResourceKind,
    SnapshotReason,
};

impl ResourceManager {
    /// 为指定实例创建一份当前受管资源快照（默认每个实例滚动保留最近 3 份）。
    pub fn create_instance_snapshot(
        &self,
        instance_id: &str,
        reason: SnapshotReason,
    ) -> Result<InstanceSnapshot> {
        self.create_instance_snapshot_with_limit(
            instance_id,
            reason,
            DEFAULT_MAX_SNAPSHOTS_PER_INSTANCE,
        )
    }

    /// 为指定实例创建一份资源快照，并显式指定滚动保留上限。
    pub(crate) fn create_instance_snapshot_with_limit(
        &self,
        instance_id: &str,
        reason: SnapshotReason,
        max_keep: usize,
    ) -> Result<InstanceSnapshot> {
        // 校验实例存在
        let _ = self.instances.get(instance_id)?;
        let current_refs = self.index.list_instance_resources(instance_id, None)?;
        let entries: Vec<InstanceSnapshotEntry> = current_refs
            .into_iter()
            .map(|r| InstanceSnapshotEntry {
                relative_path: r.relative_path,
                blob_sha256: r.blob_sha256,
                kind: r.kind,
                enabled: r.enabled,
            })
            .collect();
        self.index
            .create_instance_snapshot(instance_id, reason, &entries, max_keep)
    }

    /// 按创建时间倒序（最新在前）列出指定实例的可用快照。
    pub fn list_instance_snapshots(&self, instance_id: &str) -> Result<Vec<InstanceSnapshot>> {
        self.index.list_instance_snapshots(instance_id)
    }

    /// 删除指定单条快照（释放仅由该快照保护的旧 blob 供后续 GC 回收）。
    pub fn delete_instance_snapshot(&self, snapshot_id: &str) -> Result<bool> {
        self.index.delete_instance_snapshot(snapshot_id)
    }

    /// 删除指定实例的全部快照。
    #[cfg(test)]
    pub(crate) fn delete_all_instance_snapshots(&self, instance_id: &str) -> Result<usize> {
        self.index.delete_all_instance_snapshots(instance_id)
    }

    /// 将指定实例的受管资源全量回滚到目标快照时刻的状态。
    ///
    /// - **前置校验**：在触碰磁盘与索引前，先校验快照引用的全部 blob 均完整存在于 CAS；
    ///   若任一 blob 缺失则立即返回 [`ContentError::SnapshotRollback`]，绝不破坏当前目录。
    /// - **全量对账**：
    ///   1. 移除快照中不存在的新增文件/依赖（解除硬链接并清理 `instance_resources` 索引）；
    ///   2. 重新硬链接恢复快照记录的旧 blob 及 `.disabled` 启停状态，并同步 `instance_resources` 索引。
    pub fn rollback_instance_snapshot(
        &self,
        instance_id: &str,
        snapshot_id: &str,
    ) -> Result<RollbackReport> {
        let record = self.instances.get(instance_id)?;
        let Some((snapshot, entries)) = self.index.get_instance_snapshot(snapshot_id)? else {
            return Err(ContentError::SnapshotRollback {
                detail: format!("snapshot not found: {snapshot_id}"),
            });
        };
        if snapshot.instance_id != instance_id {
            return Err(ContentError::SnapshotRollback {
                detail: format!(
                    "snapshot '{snapshot_id}' belongs to instance '{}', not '{instance_id}'",
                    snapshot.instance_id
                ),
            });
        }

        // 1. 前置校验：确保快照引用的每个 blob 均存在于 CAS
        let mut missing_blobs = Vec::new();
        for entry in &entries {
            if self.blobs.get_path(&entry.blob_sha256)?.is_none() {
                missing_blobs.push(entry.blob_sha256.as_str());
            }
        }
        if !missing_blobs.is_empty() {
            return Err(ContentError::SnapshotRollback {
                detail: format!(
                    "missing {} required blob(s) in CAS for snapshot '{snapshot_id}': {}",
                    missing_blobs.len(),
                    missing_blobs.join(", ")
                ),
            });
        }

        // 2. 规范化快照目标清单并读取当前实例索引
        let mut target_entries: HashMap<Cow<'_, str>, &InstanceSnapshotEntry> =
            HashMap::with_capacity(entries.len());
        for entry in &entries {
            let expected_rel = reconcile_disabled_rel_path(&entry.relative_path, entry.enabled);
            target_entries.insert(expected_rel, entry);
        }

        struct CurrentResourceState {
            blob_sha256: String,
            enabled: bool,
            kind: ResourceKind,
        }

        let current_refs = self.index.list_instance_resources(instance_id, None)?;
        let current_map: HashMap<String, CurrentResourceState> = current_refs
            .into_iter()
            .map(|r| {
                (
                    r.relative_path,
                    CurrentResourceState {
                        blob_sha256: r.blob_sha256,
                        enabled: r.enabled,
                        kind: r.kind,
                    },
                )
            })
            .collect();

        let mut report = RollbackReport {
            snapshot_id: snapshot_id.to_owned(),
            restored: 0,
            removed: 0,
            unchanged: 0,
        };

        // 3. 移除快照之外的新增/变更路径文件并清理索引
        for (rel_path, cur_ref) in &current_map {
            if !target_entries.contains_key(rel_path.as_str()) {
                let abs_path = record.instance_dir.join(rel_path);
                let old_blob_path = self.blobs.get_path(&cur_ref.blob_sha256)?;
                unlink_resource(&abs_path, old_blob_path.as_deref())?;
                self.index.remove_instance_resource(instance_id, rel_path)?;
                report.removed += 1;
            }
        }

        // 4. 恢复快照中的所有条目（保留 .disabled 启停状态与硬链接去重）
        for (expected_rel, entry) in target_entries {
            let abs_path = record.instance_dir.join(expected_rel.as_ref());
            if let Some(cur_ref) = current_map.get(expected_rel.as_ref()) {
                if cur_ref.blob_sha256.eq_ignore_ascii_case(&entry.blob_sha256)
                    && cur_ref.enabled == entry.enabled
                    && cur_ref.kind == entry.kind
                    && abs_path.is_file()
                {
                    report.unchanged += 1;
                    continue;
                }
                // 同路径内容变更：先解除旧硬链接并恢复旧 blob 的只读保护
                let old_blob_path = self.blobs.get_path(&cur_ref.blob_sha256)?;
                unlink_resource(&abs_path, old_blob_path.as_deref())?;
            }

            self.link_blob_to_relative_path(
                instance_id,
                &entry.blob_sha256,
                &expected_rel,
                entry.kind,
            )?;
            report.restored += 1;
        }

        Ok(report)
    }
}

/// 确保相对路径的 `.disabled` 后缀与快照记录的 `enabled` 布尔值完全一致。
fn reconcile_disabled_rel_path(rel_path: &str, enabled: bool) -> Cow<'_, str> {
    let currently_disabled = is_disabled_path(Path::new(rel_path));
    if enabled && currently_disabled {
        Cow::Borrowed(rel_path.strip_suffix(DISABLED_SUFFIX).unwrap_or(rel_path))
    } else if !enabled && !currently_disabled {
        Cow::Owned(format!("{rel_path}{DISABLED_SUFFIX}"))
    } else {
        Cow::Borrowed(rel_path)
    }
}

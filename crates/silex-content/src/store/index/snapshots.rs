//! 实例资源快照的持久化创建、滚动保留、查询与删除操作。

use rusqlite::{OptionalExtension as _, params};
use uuid::Uuid;

use crate::error::Result;
use crate::store::index::ResourceIndex;
use crate::store::index::schema::{normalize_rel_path, unix_timestamp_secs};
use crate::store::model::{InstanceSnapshot, InstanceSnapshotEntry, ResourceKind, SnapshotReason};

impl ResourceIndex {
    /// 为指定实例创建一份资源快照，并按 `max_keep` 滚动淘汰最旧快照。
    ///
    /// 若 `max_keep == 0`，则不执行自动淘汰。
    pub(crate) fn create_instance_snapshot(
        &self,
        instance_id: &str,
        reason: &SnapshotReason,
        entries: &[InstanceSnapshotEntry],
        max_keep: usize,
    ) -> Result<InstanceSnapshot> {
        let mut conn = self.lock_conn()?;
        let tx = conn.transaction()?;

        let id = Uuid::new_v4().to_string();
        let created_at = unix_timestamp_secs();

        tx.execute(
            r#"
            INSERT INTO instance_snapshots (id, instance_id, reason, created_at)
            VALUES (?1, ?2, ?3, ?4)
            "#,
            params![id, instance_id, reason.as_str(), created_at],
        )?;

        {
            let mut stmt = tx.prepare(
                r#"
                INSERT INTO instance_snapshot_entries (
                    snapshot_id, relative_path, blob_sha256, kind, enabled
                ) VALUES (?1, ?2, ?3, ?4, ?5)
                "#,
            )?;
            for entry in entries {
                stmt.execute(params![
                    id,
                    normalize_rel_path(&entry.relative_path),
                    entry.blob_sha256.trim().to_ascii_lowercase(),
                    entry.kind.as_str(),
                    i64::from(entry.enabled),
                ])?;
            }
        }

        if max_keep > 0 {
            tx.execute(
                r#"
                DELETE FROM instance_snapshots
                WHERE instance_id = ?1
                  AND id NOT IN (
                      SELECT id FROM instance_snapshots
                      WHERE instance_id = ?1
                      ORDER BY created_at DESC, rowid DESC
                      LIMIT ?2
                  )
                "#,
                params![instance_id, max_keep as i64],
            )?;
        }

        tx.commit()?;

        Ok(InstanceSnapshot {
            id,
            instance_id: instance_id.to_owned(),
            reason: reason.clone(),
            created_at,
            resource_count: entries.len(),
        })
    }

    /// 按创建时间倒序（最新在前）列出指定实例的全部活跃快照。
    pub(crate) fn list_instance_snapshots(
        &self,
        instance_id: &str,
    ) -> Result<Vec<InstanceSnapshot>> {
        let conn = self.lock_conn()?;
        let mut stmt = conn.prepare(
            r#"
            SELECT s.id, s.instance_id, s.reason, s.created_at,
                   (SELECT COUNT(*) FROM instance_snapshot_entries e WHERE e.snapshot_id = s.id)
            FROM instance_snapshots s
            WHERE s.instance_id = ?1
            ORDER BY s.created_at DESC, s.rowid DESC
            "#,
        )?;
        let rows = stmt.query_map(params![instance_id], |row| {
            let id: String = row.get(0)?;
            let inst_id: String = row.get(1)?;
            let reason_raw: String = row.get(2)?;
            let created_at: i64 = row.get(3)?;
            let count: i64 = row.get(4)?;
            Ok(InstanceSnapshot {
                id,
                instance_id: inst_id,
                reason: SnapshotReason::from_db_str(&reason_raw),
                created_at,
                resource_count: count.max(0) as usize,
            })
        })?;
        let mut snapshots = Vec::new();
        for row in rows {
            snapshots.push(row?);
        }
        Ok(snapshots)
    }

    /// 读取指定快照的元数据及其包含的全部受管资源清单。
    pub(crate) fn get_instance_snapshot(
        &self,
        snapshot_id: &str,
    ) -> Result<Option<(InstanceSnapshot, Vec<InstanceSnapshotEntry>)>> {
        let conn = self.lock_conn()?;
        let header: Option<(String, String, String, i64)> = conn
            .query_row(
                r#"
                SELECT id, instance_id, reason, created_at
                FROM instance_snapshots
                WHERE id = ?1
                "#,
                params![snapshot_id],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
            )
            .optional()?;

        let Some((id, instance_id, reason_raw, created_at)) = header else {
            return Ok(None);
        };

        let mut stmt = conn.prepare(
            r#"
            SELECT relative_path, blob_sha256, kind, enabled
            FROM instance_snapshot_entries
            WHERE snapshot_id = ?1
            ORDER BY relative_path ASC
            "#,
        )?;
        let rows = stmt.query_map(params![snapshot_id], |row| {
            let relative_path: String = row.get(0)?;
            let blob_sha256: String = row.get(1)?;
            let kind_raw: String = row.get(2)?;
            let enabled: i64 = row.get(3)?;
            Ok(InstanceSnapshotEntry {
                relative_path,
                blob_sha256,
                kind: ResourceKind::from_db_str(&kind_raw),
                enabled: enabled != 0,
            })
        })?;
        let mut entries = Vec::new();
        for row in rows {
            entries.push(row?);
        }

        let snapshot = InstanceSnapshot {
            id,
            instance_id,
            reason: SnapshotReason::from_db_str(&reason_raw),
            created_at,
            resource_count: entries.len(),
        };
        Ok(Some((snapshot, entries)))
    }

    /// 删除单条指定快照（级联清理其条目，释放仅被该快照保护的 blob）。
    pub(crate) fn delete_instance_snapshot(&self, snapshot_id: &str) -> Result<bool> {
        let conn = self.lock_conn()?;
        let affected = conn.execute(
            "DELETE FROM instance_snapshots WHERE id = ?1",
            params![snapshot_id],
        )?;
        Ok(affected > 0)
    }

    /// 删除指定实例的全部快照。
    pub(crate) fn delete_all_instance_snapshots(&self, instance_id: &str) -> Result<usize> {
        let conn = self.lock_conn()?;
        let affected = conn.execute(
            "DELETE FROM instance_snapshots WHERE instance_id = ?1",
            params![instance_id],
        )?;
        Ok(affected)
    }
}

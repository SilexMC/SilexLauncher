//! 实例资源引用关联与孤儿查询操作。

use std::collections::HashSet;

use rusqlite::params;

use crate::error::Result;
use crate::store::index::ResourceIndex;
use crate::store::index::schema::{row_to_blob, row_to_instance_ref};
use crate::store::model::{IndexedBlob, InstanceResourceRef, ResourceKind};
use crate::{normalize_slashes, unix_timestamp_secs};

impl ResourceIndex {
    /// 幂等登记或更新实例与 blob 的引用关联。
    pub(crate) fn upsert_instance_resource(&self, entry: &InstanceResourceRef) -> Result<()> {
        let conn = self.lock_conn()?;
        let updated_at = if entry.updated_at > 0 {
            entry.updated_at
        } else {
            unix_timestamp_secs()
        };
        conn.execute(
            r#"
            INSERT INTO instance_resources (
                instance_id, relative_path, blob_sha256, kind, enabled, link_mode, updated_at
            ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
            ON CONFLICT(instance_id, relative_path) DO UPDATE SET
                blob_sha256 = excluded.blob_sha256,
                kind = excluded.kind,
                enabled = excluded.enabled,
                link_mode = excluded.link_mode,
                updated_at = excluded.updated_at
            "#,
            params![
                entry.instance_id,
                normalize_slashes(&entry.relative_path),
                entry.blob_sha256.to_ascii_lowercase(),
                entry.kind.as_str(),
                i64::from(entry.enabled),
                entry.link_mode.as_str(),
                updated_at,
            ],
        )?;
        Ok(())
    }

    /// 在单个 SQLite 事务中批量幂等登记或更新实例与 blob 的引用关联。
    pub(crate) fn upsert_instance_resources_batch(
        &self,
        entries: &[InstanceResourceRef],
    ) -> Result<()> {
        if entries.is_empty() {
            return Ok(());
        }
        let mut conn = self.lock_conn()?;
        let tx = conn.transaction()?;
        let now = unix_timestamp_secs();
        {
            let mut stmt = tx.prepare(
                r#"
                INSERT INTO instance_resources (
                    instance_id, relative_path, blob_sha256, kind, enabled, link_mode, updated_at
                ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
                ON CONFLICT(instance_id, relative_path) DO UPDATE SET
                    blob_sha256 = excluded.blob_sha256,
                    kind = excluded.kind,
                    enabled = excluded.enabled,
                    link_mode = excluded.link_mode,
                    updated_at = excluded.updated_at
                "#,
            )?;
            for entry in entries {
                let updated_at = if entry.updated_at > 0 {
                    entry.updated_at
                } else {
                    now
                };
                stmt.execute(params![
                    entry.instance_id,
                    normalize_slashes(&entry.relative_path),
                    entry.blob_sha256.to_ascii_lowercase(),
                    entry.kind.as_str(),
                    i64::from(entry.enabled),
                    entry.link_mode.as_str(),
                    updated_at,
                ])?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    /// 删除单条实例资源引用记录。
    pub(crate) fn remove_instance_resource(
        &self,
        instance_id: &str,
        relative_path: &str,
    ) -> Result<bool> {
        let conn = self.lock_conn()?;
        let affected = conn.execute(
            "DELETE FROM instance_resources WHERE instance_id = ?1 AND relative_path = ?2",
            params![instance_id, normalize_slashes(relative_path)],
        )?;
        Ok(affected > 0)
    }

    /// 删除指定实例的全部资源引用记录（用于实例删除或全量重扫）。
    pub(crate) fn remove_all_instance_resources(&self, instance_id: &str) -> Result<usize> {
        let conn = self.lock_conn()?;
        let affected = conn.execute(
            "DELETE FROM instance_resources WHERE instance_id = ?1",
            params![instance_id],
        )?;
        Ok(affected)
    }

    /// 列出指定实例下已登记的资源引用（可选按资源类别过滤）。
    pub(crate) fn list_instance_resources(
        &self,
        instance_id: &str,
        kind: Option<ResourceKind>,
    ) -> Result<Vec<InstanceResourceRef>> {
        let conn = self.lock_conn()?;
        let kind_filter = kind.map(ResourceKind::as_str);
        let mut stmt = conn.prepare(
            r#"
            SELECT instance_id, relative_path, blob_sha256, kind, enabled, link_mode, updated_at
            FROM instance_resources
            WHERE instance_id = ?1
              AND (?2 IS NULL OR kind = ?2)
            ORDER BY relative_path ASC
            "#,
        )?;
        let rows = stmt.query_map(params![instance_id, kind_filter], row_to_instance_ref)?;
        let mut results = Vec::new();
        for row in rows {
            results.push(row?);
        }
        Ok(results)
    }

    /// 查询指定 blob 当前被引用的实例条目总数。
    #[cfg(test)]
    pub(crate) fn blob_reference_count(&self, sha256: &str) -> Result<usize> {
        let conn = self.lock_conn()?;
        let count: i64 = conn.query_row(
            "SELECT COUNT(*) FROM instance_resources WHERE blob_sha256 = ?1",
            params![sha256.trim().to_ascii_lowercase()],
            |row| row.get(0),
        )?;
        Ok(count.max(0) as usize)
    }

    /// 返回当前所有仍在被至少一个实例或活跃快照引用的 blob SHA-256 集合（供 GC 保护使用）。
    pub(crate) fn list_referenced_sha256(&self) -> Result<HashSet<String>> {
        let conn = self.lock_conn()?;
        let mut stmt = conn.prepare(
            r#"
            SELECT blob_sha256 FROM instance_resources
            UNION
            SELECT blob_sha256 FROM instance_snapshot_entries
            "#,
        )?;
        let rows = stmt.query_map([], |row| row.get::<_, String>(0))?;
        let mut set = HashSet::new();
        for row in rows {
            set.insert(row?);
        }
        Ok(set)
    }

    /// 返回当前仅被活跃实例直接引用的 blob SHA-256 集合（不含快照引用）。
    pub(crate) fn list_active_instance_sha256(&self) -> Result<HashSet<String>> {
        let conn = self.lock_conn()?;
        let mut stmt = conn.prepare("SELECT DISTINCT blob_sha256 FROM instance_resources")?;
        let rows = stmt.query_map([], |row| row.get::<_, String>(0))?;
        let mut set = HashSet::new();
        for row in rows {
            set.insert(row?);
        }
        Ok(set)
    }

    /// 返回当前被任意实例快照引用的 blob SHA-256 集合。
    pub(crate) fn list_snapshot_referenced_sha256(&self) -> Result<HashSet<String>> {
        let conn = self.lock_conn()?;
        let mut stmt =
            conn.prepare("SELECT DISTINCT blob_sha256 FROM instance_snapshot_entries")?;
        let rows = stmt.query_map([], |row| row.get::<_, String>(0))?;
        let mut set = HashSet::new();
        for row in rows {
            set.insert(row?);
        }
        Ok(set)
    }

    /// 查询所有未被任何实例或活跃快照引用的孤儿 blob 记录。
    pub(crate) fn list_orphan_blobs(&self) -> Result<Vec<IndexedBlob>> {
        let conn = self.lock_conn()?;
        let mut stmt = conn.prepare(
            r#"
            SELECT b.sha256, b.sha1, b.sha512, b.size, b.kind, b.display_name, b.mod_id,
                   b.version, b.description, b.authors_json, b.loader, b.icon_path,
                   b.pack_format, b.modrinth_project_id, b.modrinth_version_id,
                   b.created_at, b.updated_at
            FROM blobs b
            WHERE NOT EXISTS (
                SELECT 1 FROM instance_resources r WHERE r.blob_sha256 = b.sha256
            )
              AND NOT EXISTS (
                SELECT 1 FROM instance_snapshot_entries se WHERE se.blob_sha256 = b.sha256
            )
            ORDER BY b.updated_at ASC
            "#,
        )?;
        let rows = stmt.query_map([], row_to_blob)?;
        let mut orphans = Vec::new();
        for row in rows {
            orphans.push(row?);
        }
        Ok(orphans)
    }
}

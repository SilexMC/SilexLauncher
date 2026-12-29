//! SQLite 资源索引库 Schema 定义、迁移逻辑与行映射辅助函数。

use std::time::{SystemTime, UNIX_EPOCH};

use rusqlite::{Connection, Row};

use crate::error::Result;
use crate::store::model::{
    BlobHashes, IndexedBlob, InstanceResourceRef, LinkMode, ResourceKind, ResourceMetadata,
};

/// 当前资源索引数据库 Schema 版本号。
pub(crate) const SCHEMA_VERSION: u32 = 2;

/// v1 初始建表与索引 SQL。
const MIGRATION_V1_SQL: &str = r#"
CREATE TABLE IF NOT EXISTS blobs (
    sha256 TEXT PRIMARY KEY,
    sha1 TEXT NOT NULL,
    sha512 TEXT NOT NULL,
    size INTEGER NOT NULL,
    kind TEXT NOT NULL,
    display_name TEXT NOT NULL,
    mod_id TEXT,
    version TEXT,
    description TEXT,
    authors_json TEXT NOT NULL DEFAULT '[]',
    loader TEXT,
    icon_path TEXT,
    pack_format INTEGER,
    modrinth_project_id TEXT,
    modrinth_version_id TEXT,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_blobs_sha1 ON blobs(sha1);
CREATE INDEX IF NOT EXISTS idx_blobs_sha512 ON blobs(sha512);
CREATE INDEX IF NOT EXISTS idx_blobs_kind ON blobs(kind);
CREATE INDEX IF NOT EXISTS idx_blobs_modrinth_project ON blobs(modrinth_project_id);

CREATE TABLE IF NOT EXISTS instance_resources (
    instance_id TEXT NOT NULL,
    relative_path TEXT NOT NULL,
    blob_sha256 TEXT NOT NULL,
    kind TEXT NOT NULL,
    enabled INTEGER NOT NULL DEFAULT 1,
    link_mode TEXT NOT NULL,
    updated_at INTEGER NOT NULL,
    PRIMARY KEY (instance_id, relative_path),
    FOREIGN KEY (blob_sha256) REFERENCES blobs(sha256) ON DELETE CASCADE
);

CREATE INDEX IF NOT EXISTS idx_inst_res_blob ON instance_resources(blob_sha256);
CREATE INDEX IF NOT EXISTS idx_inst_res_instance_kind ON instance_resources(instance_id, kind);
"#;

/// v2 实例快照表与快照条目表建表 SQL。
const MIGRATION_V2_SQL: &str = r#"
CREATE TABLE IF NOT EXISTS instance_snapshots (
    id TEXT PRIMARY KEY,
    instance_id TEXT NOT NULL,
    reason TEXT NOT NULL,
    created_at INTEGER NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_inst_snapshots_instance_created
    ON instance_snapshots(instance_id, created_at DESC);

CREATE TABLE IF NOT EXISTS instance_snapshot_entries (
    snapshot_id TEXT NOT NULL,
    relative_path TEXT NOT NULL,
    blob_sha256 TEXT NOT NULL,
    kind TEXT NOT NULL,
    enabled INTEGER NOT NULL DEFAULT 1,
    PRIMARY KEY (snapshot_id, relative_path),
    FOREIGN KEY (snapshot_id) REFERENCES instance_snapshots(id) ON DELETE CASCADE,
    FOREIGN KEY (blob_sha256) REFERENCES blobs(sha256) ON DELETE RESTRICT
);

CREATE INDEX IF NOT EXISTS idx_inst_snap_entries_blob
    ON instance_snapshot_entries(blob_sha256);
"#;

/// 按 `PRAGMA user_version` 幂等执行版本化 Schema 迁移。
pub(super) fn run_migrations(conn: &mut Connection) -> Result<()> {
    let current_version: u32 = conn.query_row("PRAGMA user_version", [], |row| row.get(0))?;
    if current_version < 1 {
        let tx = conn.transaction()?;
        tx.execute_batch(MIGRATION_V1_SQL)?;
        tx.pragma_update(None, "user_version", 1u32)?;
        tx.commit()?;
    }
    if current_version < 2 {
        let tx = conn.transaction()?;
        tx.execute_batch(MIGRATION_V2_SQL)?;
        tx.pragma_update(None, "user_version", SCHEMA_VERSION)?;
        tx.commit()?;
    }
    Ok(())
}

/// 将 SQLite 查询行映射为 [`IndexedBlob`]。
pub(super) fn row_to_blob(row: &Row<'_>) -> rusqlite::Result<IndexedBlob> {
    let sha256: String = row.get(0)?;
    let sha1: String = row.get(1)?;
    let sha512: String = row.get(2)?;
    let size: i64 = row.get(3)?;
    let kind_raw: String = row.get(4)?;
    let display_name: String = row.get(5)?;
    let mod_id: Option<String> = row.get(6)?;
    let version: Option<String> = row.get(7)?;
    let description: Option<String> = row.get(8)?;
    let authors_json: String = row.get(9)?;
    let loader: Option<String> = row.get(10)?;
    let icon_path: Option<String> = row.get(11)?;
    let pack_format: Option<i64> = row.get(12)?;
    let modrinth_project_id: Option<String> = row.get(13)?;
    let modrinth_version_id: Option<String> = row.get(14)?;
    let created_at: i64 = row.get(15)?;
    let updated_at: i64 = row.get(16)?;

    let authors: Vec<String> = serde_json::from_str(&authors_json).unwrap_or_default();

    Ok(IndexedBlob {
        hashes: BlobHashes {
            sha1,
            sha256,
            sha512,
            size: size.max(0) as u64,
        },
        metadata: ResourceMetadata {
            kind: ResourceKind::from_db_str(&kind_raw),
            id: mod_id,
            name: display_name,
            version,
            description,
            authors,
            loader,
            icon_path,
            pack_format,
        },
        modrinth_project_id,
        modrinth_version_id,
        created_at,
        updated_at,
    })
}

/// 将 SQLite 查询行映射为 [`InstanceResourceRef`]。
pub(super) fn row_to_instance_ref(row: &Row<'_>) -> rusqlite::Result<InstanceResourceRef> {
    let instance_id: String = row.get(0)?;
    let relative_path: String = row.get(1)?;
    let blob_sha256: String = row.get(2)?;
    let kind_raw: String = row.get(3)?;
    let enabled: i64 = row.get(4)?;
    let link_mode_raw: String = row.get(5)?;
    let updated_at: i64 = row.get(6)?;

    Ok(InstanceResourceRef {
        instance_id,
        relative_path,
        blob_sha256,
        kind: ResourceKind::from_db_str(&kind_raw),
        enabled: enabled != 0,
        link_mode: LinkMode::from_db_str(&link_mode_raw),
        updated_at,
    })
}

/// 统一相对路径分隔符为 `/`。
pub(super) fn normalize_rel_path(path: &str) -> String {
    path.replace('\\', "/")
}

/// 返回当前 Unix 秒级时间戳。
pub(super) fn unix_timestamp_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

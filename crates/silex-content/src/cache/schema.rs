//! 远程缓存数据库（`remote_cache.db`）的 SQLite Schema 定义与版本化迁移。
//!
//! 严格约定：SQLite 仅存储元数据文本与图片相对路径（`rel_path`），绝不存储图片二进制 BLOB。

use std::time::{SystemTime, UNIX_EPOCH};

use rusqlite::{Connection, Row};

use crate::cache::types::{ImageCacheRecord, MetadataEntry};
use crate::error::Result;

/// 远程缓存数据库当前 Schema 版本号。
pub const REMOTE_CACHE_SCHEMA_VERSION: u32 = 2;

/// SQLite 并发写锁等待超时（毫秒）。
pub(super) const BUSY_TIMEOUT_MS: u64 = 5_000;

/// SQLite `auto_vacuum = INCREMENTAL` 对应的 PRAGMA 数值。
const AUTO_VACUUM_INCREMENTAL: i64 = 2;

/// 配置 SQLite 连接性能与空间回收 PRAGMA。
///
/// 若当前数据库未启用 `auto_vacuum = INCREMENTAL`（值不为 `2`），则切换并立即执行一次 `VACUUM`
/// 使其对既有数据库文件生效。
pub(super) fn configure_pragmas(conn: &mut Connection, enable_wal: bool) -> Result<()> {
    conn.execute_batch(
        r#"
        PRAGMA cache_size = -2000;
        PRAGMA temp_store = MEMORY;
        "#,
    )?;
    if enable_wal {
        conn.execute_batch(
            r#"
            PRAGMA journal_mode = WAL;
            PRAGMA synchronous = NORMAL;
            PRAGMA journal_size_limit = 8388608;
            "#,
        )?;
    }

    let auto_vacuum: i64 = conn.query_row("PRAGMA auto_vacuum", [], |row| row.get(0))?;
    if auto_vacuum != AUTO_VACUUM_INCREMENTAL {
        conn.execute_batch("PRAGMA auto_vacuum = INCREMENTAL; VACUUM;")?;
    }
    Ok(())
}

/// 增量归还最多 256 个空闲页给操作系统，控制数据库物理文件体积。
pub(super) fn incremental_vacuum(conn: &Connection) -> Result<()> {
    conn.execute_batch("PRAGMA incremental_vacuum(256);")?;
    Ok(())
}

/// v1 初始建表与索引 SQL。
const MIGRATION_V1_SQL: &str = r#"
CREATE TABLE IF NOT EXISTS metadata_cache (
    cache_key TEXT PRIMARY KEY,
    category TEXT NOT NULL,
    payload TEXT NOT NULL,
    etag TEXT,
    last_modified TEXT,
    fetched_at INTEGER NOT NULL,
    last_accessed_at INTEGER NOT NULL,
    size_bytes INTEGER NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_metadata_cache_category
    ON metadata_cache(category);
CREATE INDEX IF NOT EXISTS idx_metadata_cache_last_accessed
    ON metadata_cache(last_accessed_at);

CREATE TABLE IF NOT EXISTS image_cache (
    url_hash TEXT PRIMARY KEY,
    source_url TEXT NOT NULL,
    rel_path TEXT NOT NULL,
    width INTEGER NOT NULL,
    height INTEGER NOT NULL,
    size_bytes INTEGER NOT NULL,
    etag TEXT,
    fetched_at INTEGER NOT NULL,
    last_accessed_at INTEGER NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_image_cache_last_accessed
    ON image_cache(last_accessed_at);
"#;

/// v2 增量迁移：为 `image_cache` 补充 `light_backdrop` 持久化列（允许 `NULL` 兼容 v1 存量行）。
const MIGRATION_V2_SQL: &str = "ALTER TABLE image_cache ADD COLUMN light_backdrop INTEGER;";

/// 按 `PRAGMA user_version` 幂等执行版本化 Schema 迁移。
pub(super) fn run_migrations(conn: &mut Connection) -> Result<()> {
    let current_version: u32 = conn.query_row("PRAGMA user_version", [], |row| row.get(0))?;
    if current_version < REMOTE_CACHE_SCHEMA_VERSION {
        let tx = conn.transaction()?;
        if current_version < 1 {
            tx.execute_batch(MIGRATION_V1_SQL)?;
        }
        if current_version < 2 {
            let has_light_backdrop = {
                let mut stmt = tx.prepare("PRAGMA table_info(image_cache)")?;
                let cols = stmt.query_map([], |row| row.get::<_, String>(1))?;
                let mut found = false;
                for col in cols {
                    if col? == "light_backdrop" {
                        found = true;
                        break;
                    }
                }
                found
            };
            if !has_light_backdrop {
                tx.execute_batch(MIGRATION_V2_SQL)?;
            }
        }
        tx.pragma_update(None, "user_version", REMOTE_CACHE_SCHEMA_VERSION)?;
        tx.commit()?;
    }
    Ok(())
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

/// 查询元数据表与图片表各自的字节占用，返回 `(metadata_bytes, image_bytes)`。
pub(super) fn query_usage_bytes(conn: &Connection) -> Result<(u64, u64)> {
    let (meta, img): (i64, i64) = conn.query_row(
        r#"
        SELECT
            (SELECT COALESCE(SUM(size_bytes), 0) FROM metadata_cache),
            (SELECT COALESCE(SUM(size_bytes), 0) FROM image_cache)
        "#,
        [],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?;
    Ok((meta.max(0) as u64, img.max(0) as u64))
}

/// 将 `metadata_cache` 行映射为 [`MetadataEntry`]。
pub(super) fn row_to_metadata_entry(row: &Row<'_>) -> rusqlite::Result<MetadataEntry> {
    let size_bytes: i64 = row.get(7)?;
    Ok(MetadataEntry {
        cache_key: row.get(0)?,
        category: row.get(1)?,
        payload: row.get(2)?,
        etag: row.get(3)?,
        last_modified: row.get(4)?,
        fetched_at: row.get(5)?,
        last_accessed_at: row.get(6)?,
        size_bytes: size_bytes.max(0) as u64,
    })
}

/// 将 `image_cache` 行映射为 [`ImageCacheRecord`]。
pub(super) fn row_to_image_record(row: &Row<'_>) -> rusqlite::Result<ImageCacheRecord> {
    let width: i64 = row.get(3)?;
    let height: i64 = row.get(4)?;
    let size_bytes: i64 = row.get(5)?;
    let light_backdrop: Option<i64> = row.get(9)?;
    Ok(ImageCacheRecord {
        url_hash: row.get(0)?,
        source_url: row.get(1)?,
        rel_path: row.get(2)?,
        width: width.max(0) as u32,
        height: height.max(0) as u32,
        size_bytes: size_bytes.max(0) as u64,
        etag: row.get(6)?,
        fetched_at: row.get(7)?,
        last_accessed_at: row.get(8)?,
        light_backdrop: light_backdrop.map(|v| v != 0),
    })
}

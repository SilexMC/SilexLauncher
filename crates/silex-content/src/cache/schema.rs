//! 远程缓存数据库（`remote_cache.db`）的 SQLite Schema 定义与版本化迁移。
//!
//! 严格约定：SQLite 仅存储元数据文本与图片相对路径（`rel_path`），绝不存储图片二进制 BLOB。

use std::time::{SystemTime, UNIX_EPOCH};

use rusqlite::Connection;

use crate::error::Result;

/// 远程缓存数据库当前 Schema 版本号。
pub const REMOTE_CACHE_SCHEMA_VERSION: u32 = 2;

/// SQLite 并发写锁等待超时（毫秒）。
pub(super) const BUSY_TIMEOUT_MS: u64 = 5_000;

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

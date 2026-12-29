//! 远程缓存数据库（`remote_cache.db`）的 SQLite Schema 定义与版本化迁移。
//!
//! 严格约定：SQLite 仅存储元数据文本与图片相对路径（`rel_path`），绝不存储图片二进制 BLOB。

use std::time::{SystemTime, UNIX_EPOCH};

use rusqlite::{Connection, Row};

use crate::cache::storage::codec::decode_payload;
use crate::cache::types::{ImageCacheRecord, MetadataEntry};
use crate::error::Result;

/// 远程缓存数据库当前 Schema 版本号。
pub(crate) const REMOTE_CACHE_SCHEMA_VERSION: u32 = 3;

/// SQLite 并发写锁等待超时（毫秒）。
pub(in crate::cache) const BUSY_TIMEOUT_MS: u64 = 5_000;

/// SQLite `auto_vacuum = INCREMENTAL` 对应的 PRAGMA 数值。
const AUTO_VACUUM_INCREMENTAL: i64 = 2;

/// 配置 SQLite 连接性能与空间回收 PRAGMA。
///
/// 必须在 `PRAGMA journal_mode = WAL` 之前设置 `auto_vacuum = INCREMENTAL`，
/// 避免新建空库先写入 `auto_vacuum = NONE` 文件头导致后续空库 `VACUUM` 跳过重写；
/// 若既有数据库仍未启用 `INCREMENTAL`（值不为 `2`），则执行一次 `VACUUM` 使其生效。
pub(in crate::cache) fn configure_pragmas(conn: &mut Connection, enable_wal: bool) -> Result<()> {
    conn.execute_batch(
        r#"
        PRAGMA cache_size = -2000;
        PRAGMA temp_store = MEMORY;
        PRAGMA auto_vacuum = INCREMENTAL;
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

/// 配置独立只读连接的 SQLite PRAGMA（强制 `query_only = ON` 并复用页缓存与内存临时表）。
pub(in crate::cache) fn configure_read_only_pragmas(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        r#"
        PRAGMA query_only = ON;
        PRAGMA cache_size = -2000;
        PRAGMA temp_store = MEMORY;
        "#,
    )?;
    Ok(())
}

/// 运行期单次增量回收最大空闲页数上限（2,048 页，约 8 MiB）。
pub(in crate::cache) const MAX_RUNTIME_VACUUM_PAGES: i64 = 2_048;

/// 执行 `PRAGMA incremental_vacuum(pages)` 并完整消费结果集，确保 SQLite 真正归还空闲页。
///
/// `pages == 0` 表示归还全部空闲页；`pages > 0` 表示最多归还 `pages` 页。
pub(in crate::cache) fn run_incremental_vacuum(conn: &Connection, pages: i64) -> Result<()> {
    let sql = format!("PRAGMA incremental_vacuum({pages})");
    let mut stmt = conn.prepare(&sql)?;
    let mut rows = stmt.query([])?;
    while rows.next()?.is_some() {}
    Ok(())
}

/// 运行期有界增量回收：查询 `PRAGMA freelist_count`，当存在空闲页时按上限 2,048 页归还操作系统，
/// 避免在写入/淘汰路径长时间持有写锁。
pub(in crate::cache) fn incremental_vacuum_bounded(conn: &Connection) -> Result<()> {
    let freelist: i64 = conn.query_row("PRAGMA freelist_count", [], |row| row.get(0))?;
    if freelist > 0 {
        let pages = freelist.min(MAX_RUNTIME_VACUUM_PAGES);
        run_incremental_vacuum(conn, pages)?;
    }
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

/// v3 增量迁移：新增 `metadata_cache` 压缩编码与热度治理列（按需幂等追加）。
const MIGRATION_V3_COLUMNS: [(&str, &str); 4] = [
    (
        "encoding",
        "ALTER TABLE metadata_cache ADD COLUMN encoding INTEGER NOT NULL DEFAULT 0;",
    ),
    (
        "raw_size_bytes",
        "ALTER TABLE metadata_cache ADD COLUMN raw_size_bytes INTEGER NOT NULL DEFAULT 0;",
    ),
    (
        "hit_count",
        "ALTER TABLE metadata_cache ADD COLUMN hit_count INTEGER NOT NULL DEFAULT 1;",
    ),
    (
        "pinned",
        "ALTER TABLE metadata_cache ADD COLUMN pinned INTEGER NOT NULL DEFAULT 0;",
    ),
];

/// v3 增量迁移：分类 LRU 复合索引与存量膨胀数据清理。
const MIGRATION_V3_POST_SQL: &str = r#"
CREATE INDEX IF NOT EXISTS idx_metadata_cache_cat_lru
    ON metadata_cache(category, last_accessed_at ASC, cache_key ASC);
UPDATE metadata_cache
    SET raw_size_bytes = size_bytes
    WHERE raw_size_bytes = 0;
DELETE FROM metadata_cache
    WHERE category = 'modrinth:versions';
"#;

/// 检查指定数据表是否已包含给定列名。
fn has_column(conn: &Connection, table: &str, column: &str) -> Result<bool> {
    let sql = format!("PRAGMA table_info({table})");
    let mut stmt = conn.prepare(&sql)?;
    let cols = stmt.query_map([], |row| row.get::<_, String>(1))?;
    for col in cols {
        if col? == column {
            return Ok(true);
        }
    }
    Ok(false)
}

/// 按 `PRAGMA user_version` 幂等执行版本化 Schema 迁移。
pub(in crate::cache) fn run_migrations(conn: &mut Connection) -> Result<()> {
    let current_version: u32 = conn.query_row("PRAGMA user_version", [], |row| row.get(0))?;
    if current_version < REMOTE_CACHE_SCHEMA_VERSION {
        let tx = conn.transaction()?;
        if current_version < 1 {
            tx.execute_batch(MIGRATION_V1_SQL)?;
        }
        if current_version < 2 && !has_column(&tx, "image_cache", "light_backdrop")? {
            tx.execute_batch(MIGRATION_V2_SQL)?;
        }
        if current_version < 3 {
            for (column, alter_sql) in MIGRATION_V3_COLUMNS {
                if !has_column(&tx, "metadata_cache", column)? {
                    tx.execute_batch(alter_sql)?;
                }
            }
            tx.execute_batch(MIGRATION_V3_POST_SQL)?;
        }
        tx.pragma_update(None, "user_version", REMOTE_CACHE_SCHEMA_VERSION)?;
        tx.commit()?;

        // 仅当从已有旧版本（v1 / v2）升级到 v3 时执行全量 VACUUM 回收删除历史版本缓存释放的空间；
        // 新建数据库（current_version == 0）或已是 v3 时无需重复 VACUUM。
        if current_version > 0 && current_version < 3 {
            conn.execute_batch("VACUUM;")?;
            let _ = conn.execute_batch("PRAGMA wal_checkpoint(TRUNCATE);");
        }
    }
    Ok(())
}

/// 统一相对路径分隔符为 `/`。
pub(in crate::cache) fn normalize_rel_path(path: &str) -> String {
    path.replace('\\', "/")
}

/// 返回当前 Unix 秒级时间戳。
pub(crate) fn unix_timestamp_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// 将 `metadata_cache` 行映射为 [`MetadataEntry`]；若载荷解码/解压失败返回 `Ok(Err(reason))`
/// 以便调用方触发读路径自愈删除。
pub(in crate::cache) fn row_to_metadata_entry(
    row: &Row<'_>,
) -> rusqlite::Result<std::result::Result<MetadataEntry, &'static str>> {
    let cache_key: String = row.get(0)?;
    let category: String = row.get(1)?;
    let payload_ref = row.get_ref(2)?;
    let etag: Option<String> = row.get(3)?;
    let last_modified: Option<String> = row.get(4)?;
    let fetched_at: i64 = row.get(5)?;
    let last_accessed_at: i64 = row.get(6)?;
    let size_bytes: i64 = row.get(7)?;
    let encoding: i64 = row.get(8)?;
    let raw_size_bytes: i64 = row.get(9)?;

    let payload = match decode_payload(payload_ref, encoding) {
        Ok(text) => text,
        Err(reason) => return Ok(Err(reason)),
    };

    let size_bytes = size_bytes.max(0) as u64;
    let raw_size_bytes = if raw_size_bytes > 0 {
        raw_size_bytes as u64
    } else {
        payload.len() as u64
    };

    Ok(Ok(MetadataEntry {
        cache_key,
        category,
        payload,
        etag,
        last_modified,
        fetched_at,
        last_accessed_at,
        size_bytes,
        raw_size_bytes,
    }))
}

/// 将 `image_cache` 行映射为 [`ImageCacheRecord`]。
pub(in crate::cache) fn row_to_image_record(row: &Row<'_>) -> rusqlite::Result<ImageCacheRecord> {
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

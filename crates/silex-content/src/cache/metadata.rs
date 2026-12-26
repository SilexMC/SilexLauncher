//! 远程元数据与图片索引缓存（`RemoteCache`）：基于 SQLite 的 SWR 查询与记录 CRUD。

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use rusqlite::{Connection, OptionalExtension as _, Row, params};

use crate::cache::schema::{
    BUSY_TIMEOUT_MS, normalize_rel_path, run_migrations, unix_timestamp_secs,
};
pub(crate) use crate::cache::types::is_fresh;
pub use crate::cache::types::{
    CacheLookup, CacheStats, DEFAULT_MAX_CACHE_BYTES, EvictionReport, ImageCacheRecord,
    MetadataEntry,
};
use crate::error::{ContentError, Result};

/// `modrinth:search` 分类默认最大条目上限，防止搜索结果无界增长。
const MAX_SEARCH_CACHE_ENTRIES: i64 = 500;

/// 线程安全的远程缓存存储引擎（管理 `remote_cache.db` 与磁盘图片目录配额）。
#[derive(Debug, Clone)]
pub struct RemoteCache {
    conn: Arc<Mutex<Connection>>,
    images_dir: PathBuf,
    max_bytes: u64,
}

impl RemoteCache {
    /// 打开或创建指定路径的 `remote_cache.db` 并自动执行 Schema 迁移。
    pub fn open(db_path: PathBuf, images_dir: PathBuf, max_bytes: u64) -> Result<Self> {
        if let Some(parent) = db_path.parent() {
            fs::create_dir_all(parent).map_err(|source| ContentError::Io {
                path: parent.to_path_buf(),
                source,
            })?;
        }
        fs::create_dir_all(&images_dir).map_err(|source| ContentError::Io {
            path: images_dir.clone(),
            source,
        })?;
        let conn = Connection::open(&db_path)?;
        Self::initialize_connection(conn, images_dir, max_bytes, true)
    }

    /// 打开内存模式 SQLite 数据库（供单元测试使用），图片仍落盘在 `images_dir`。
    pub fn open_in_memory(images_dir: PathBuf, max_bytes: u64) -> Result<Self> {
        fs::create_dir_all(&images_dir).map_err(|source| ContentError::Io {
            path: images_dir.clone(),
            source,
        })?;
        let conn = Connection::open_in_memory()?;
        Self::initialize_connection(conn, images_dir, max_bytes, false)
    }

    /// 返回图片落盘根目录路径。
    pub fn images_dir(&self) -> &Path {
        &self.images_dir
    }

    /// 返回当前缓存总字节数配额上限。
    pub fn max_bytes(&self) -> u64 {
        self.max_bytes
    }

    /// 查询当前数据库记录的 `PRAGMA user_version` 版本号。
    pub fn schema_version(&self) -> Result<u32> {
        let conn = self.lock_conn()?;
        let version: u32 = conn.query_row("PRAGMA user_version", [], |row| row.get(0))?;
        Ok(version)
    }

    /// 按键查询元数据缓存并依据 `soft_ttl` 判断 `Fresh` / `Stale` / `Miss`。
    ///
    /// 命中时会自动刷新 `last_accessed_at` 以维护 LRU 热度。
    pub fn get_metadata(
        &self,
        key: &str,
        soft_ttl: Duration,
    ) -> Result<CacheLookup<MetadataEntry>> {
        let conn = self.lock_conn()?;
        let entry: Option<MetadataEntry> = conn
            .query_row(
                r#"
                SELECT cache_key, category, payload, etag, last_modified,
                       fetched_at, last_accessed_at, size_bytes
                FROM metadata_cache
                WHERE cache_key = ?1
                "#,
                params![key],
                row_to_metadata_entry,
            )
            .optional()?;

        let Some(mut entry) = entry else {
            return Ok(CacheLookup::Miss);
        };

        let now = unix_timestamp_secs();
        conn.execute(
            "UPDATE metadata_cache SET last_accessed_at = ?2 WHERE cache_key = ?1",
            params![key, now],
        )?;
        entry.last_accessed_at = now;

        if is_fresh(entry.fetched_at, now, soft_ttl) {
            Ok(CacheLookup::Fresh(entry))
        } else {
            Ok(CacheLookup::Stale(entry))
        }
    }

    /// 写入或更新元数据缓存条目，并在超出容量上限时自动执行 LRU 淘汰。
    pub fn put_metadata(
        &self,
        key: &str,
        category: &str,
        payload: &str,
        etag: Option<&str>,
        last_modified: Option<&str>,
    ) -> Result<()> {
        let now = unix_timestamp_secs();
        let size_bytes = payload.len() as i64;
        let should_evict = {
            let conn = self.lock_conn()?;
            conn.execute(
                r#"
                INSERT INTO metadata_cache (
                    cache_key, category, payload, etag, last_modified,
                    fetched_at, last_accessed_at, size_bytes
                ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
                ON CONFLICT(cache_key) DO UPDATE SET
                    category = excluded.category,
                    payload = excluded.payload,
                    etag = excluded.etag,
                    last_modified = excluded.last_modified,
                    fetched_at = excluded.fetched_at,
                    last_accessed_at = excluded.last_accessed_at,
                    size_bytes = excluded.size_bytes
                "#,
                params![
                    key,
                    category,
                    payload,
                    etag,
                    last_modified,
                    now,
                    now,
                    size_bytes
                ],
            )?;

            if category == "modrinth:search" {
                conn.execute(
                    r#"
                    DELETE FROM metadata_cache
                    WHERE cache_key IN (
                        SELECT cache_key FROM metadata_cache
                        WHERE category = 'modrinth:search'
                        ORDER BY last_accessed_at DESC, cache_key ASC
                        LIMIT -1 OFFSET ?1
                    )
                    "#,
                    params![MAX_SEARCH_CACHE_ENTRIES],
                )?;
            }

            query_total_bytes(&conn)? > self.max_bytes
        };

        if should_evict {
            let _ = self.evict_to_budget()?;
        }
        Ok(())
    }

    /// 在收到 HTTP `304 Not Modified` 后刷新元数据条目的 `fetched_at` 与 `last_accessed_at`。
    ///
    /// 若提供了新的 `etag` 或 `last_modified`，会同步更新；否则保留原值。
    pub fn touch_metadata_revalidated(
        &self,
        key: &str,
        etag: Option<&str>,
        last_modified: Option<&str>,
    ) -> Result<()> {
        let now = unix_timestamp_secs();
        let conn = self.lock_conn()?;
        conn.execute(
            r#"
            UPDATE metadata_cache
            SET fetched_at = ?2,
                last_accessed_at = ?2,
                etag = COALESCE(?3, etag),
                last_modified = COALESCE(?4, last_modified)
            WHERE cache_key = ?1
            "#,
            params![key, now, etag, last_modified],
        )?;
        Ok(())
    }

    /// 查询当前元数据与图片缓存的占用统计。
    pub fn stats(&self) -> Result<CacheStats> {
        let conn = self.lock_conn()?;
        let (metadata_count, metadata_bytes): (i64, i64) = conn.query_row(
            "SELECT COUNT(*), COALESCE(SUM(size_bytes), 0) FROM metadata_cache",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )?;
        let (image_count, image_bytes): (i64, i64) = conn.query_row(
            "SELECT COUNT(*), COALESCE(SUM(size_bytes), 0) FROM image_cache",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )?;

        let metadata_bytes = metadata_bytes.max(0) as u64;
        let image_bytes = image_bytes.max(0) as u64;
        Ok(CacheStats {
            metadata_count: metadata_count.max(0) as u64,
            metadata_bytes,
            image_count: image_count.max(0) as u64,
            image_bytes,
            total_bytes: metadata_bytes.saturating_add(image_bytes),
        })
    }

    /// 按 `url_hash` 查询 `image_cache` 表中的图片记录。
    pub fn get_image_record(&self, url_hash: &str) -> Result<Option<ImageCacheRecord>> {
        let conn = self.lock_conn()?;
        let record = conn
            .query_row(
                r#"
                SELECT url_hash, source_url, rel_path, width, height,
                       size_bytes, etag, fetched_at, last_accessed_at, light_backdrop
                FROM image_cache
                WHERE url_hash = ?1
                "#,
                params![url_hash],
                row_to_image_record,
            )
            .optional()?;
        Ok(record)
    }

    /// 更新指定图片缓存记录的 `last_accessed_at` 时间戳。
    pub(crate) fn touch_image_accessed(&self, url_hash: &str, now: i64) -> Result<()> {
        let conn = self.lock_conn()?;
        conn.execute(
            "UPDATE image_cache SET last_accessed_at = ?2 WHERE url_hash = ?1",
            params![url_hash, now],
        )?;
        Ok(())
    }

    /// 回写指定图片缓存记录的 `light_backdrop` 判定结果。
    pub(crate) fn update_image_light_backdrop(
        &self,
        url_hash: &str,
        light_backdrop: bool,
    ) -> Result<()> {
        let conn = self.lock_conn()?;
        conn.execute(
            "UPDATE image_cache SET light_backdrop = ?2 WHERE url_hash = ?1",
            params![url_hash, i64::from(light_backdrop)],
        )?;
        Ok(())
    }

    /// 写入或更新 `image_cache` 元数据记录，并在超出容量上限时自动执行 LRU 淘汰。
    pub(crate) fn upsert_image_record(&self, record: &ImageCacheRecord) -> Result<()> {
        let should_evict = {
            let conn = self.lock_conn()?;
            conn.execute(
                r#"
                INSERT INTO image_cache (
                    url_hash, source_url, rel_path, width, height,
                    size_bytes, etag, fetched_at, last_accessed_at, light_backdrop
                ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)
                ON CONFLICT(url_hash) DO UPDATE SET
                    source_url = excluded.source_url,
                    rel_path = excluded.rel_path,
                    width = excluded.width,
                    height = excluded.height,
                    size_bytes = excluded.size_bytes,
                    etag = excluded.etag,
                    fetched_at = excluded.fetched_at,
                    last_accessed_at = excluded.last_accessed_at,
                    light_backdrop = excluded.light_backdrop
                "#,
                params![
                    record.url_hash,
                    record.source_url,
                    normalize_rel_path(&record.rel_path),
                    record.width as i64,
                    record.height as i64,
                    record.size_bytes as i64,
                    record.etag,
                    record.fetched_at,
                    record.last_accessed_at,
                    record.light_backdrop.map(i64::from),
                ],
            )?;
            query_total_bytes(&conn)? > self.max_bytes
        };

        if should_evict {
            let _ = self.evict_to_budget()?;
        }
        Ok(())
    }

    /// 删除指定 `url_hash` 的 `image_cache` 记录（用于磁盘文件丢失后的自愈）。
    pub(crate) fn delete_image_record(&self, url_hash: &str) -> Result<bool> {
        let conn = self.lock_conn()?;
        let affected = conn.execute(
            "DELETE FROM image_cache WHERE url_hash = ?1",
            params![url_hash],
        )?;
        Ok(affected > 0)
    }

    /// 配置连接 PRAGMA 并执行版本化 Schema 迁移。
    fn initialize_connection(
        mut conn: Connection,
        images_dir: PathBuf,
        max_bytes: u64,
        enable_wal: bool,
    ) -> Result<Self> {
        conn.busy_timeout(Duration::from_millis(BUSY_TIMEOUT_MS))?;
        if enable_wal {
            conn.execute_batch("PRAGMA journal_mode = WAL; PRAGMA synchronous = NORMAL;")?;
        }
        run_migrations(&mut conn)?;

        Ok(Self {
            conn: Arc::new(Mutex::new(conn)),
            images_dir,
            max_bytes,
        })
    }

    /// 获取内部数据库连接互斥锁。
    pub(super) fn lock_conn(&self) -> Result<MutexGuard<'_, Connection>> {
        self.conn.lock().map_err(|_| ContentError::DatabaseLock)
    }

    #[cfg(test)]
    pub(crate) fn set_metadata_timestamps(
        &self,
        key: &str,
        fetched_at: i64,
        last_accessed_at: i64,
    ) -> Result<()> {
        let conn = self.lock_conn()?;
        conn.execute(
            "UPDATE metadata_cache SET fetched_at = ?2, last_accessed_at = ?3 WHERE cache_key = ?1",
            params![key, fetched_at, last_accessed_at],
        )?;
        Ok(())
    }

    #[cfg(test)]
    pub(crate) fn set_image_timestamps(
        &self,
        url_hash: &str,
        fetched_at: i64,
        last_accessed_at: i64,
    ) -> Result<()> {
        let conn = self.lock_conn()?;
        conn.execute(
            "UPDATE image_cache SET fetched_at = ?2, last_accessed_at = ?3 WHERE url_hash = ?1",
            params![url_hash, fetched_at, last_accessed_at],
        )?;
        Ok(())
    }
}

/// 查询两张缓存表的总字节占用。
pub(super) fn query_total_bytes(conn: &Connection) -> Result<u64> {
    let total: i64 = conn.query_row(
        r#"
        SELECT
            (SELECT COALESCE(SUM(size_bytes), 0) FROM metadata_cache)
            + (SELECT COALESCE(SUM(size_bytes), 0) FROM image_cache)
        "#,
        [],
        |row| row.get(0),
    )?;
    Ok(total.max(0) as u64)
}

/// 将 `metadata_cache` 行映射为 [`MetadataEntry`]。
fn row_to_metadata_entry(row: &Row<'_>) -> rusqlite::Result<MetadataEntry> {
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
fn row_to_image_record(row: &Row<'_>) -> rusqlite::Result<ImageCacheRecord> {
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

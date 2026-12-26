//! 远程元数据与图片索引缓存（`RemoteCache`）：基于 SQLite 的 SWR 查询与全局 LRU 配额淘汰。

use std::collections::HashSet;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use rusqlite::{Connection, OptionalExtension as _, Row, params};
use tracing::warn;

use crate::cache::schema::{
    BUSY_TIMEOUT_MS, normalize_rel_path, run_migrations, unix_timestamp_secs,
};
use crate::error::{ContentError, Result};

/// 远程缓存默认总容量上限（256 MiB）。
pub const DEFAULT_MAX_CACHE_BYTES: u64 = 256 * 1024 * 1024;

/// `modrinth:search` 分类默认最大条目上限，防止搜索结果无界增长。
const MAX_SEARCH_CACHE_ENTRIES: i64 = 500;

/// SWR（Stale-While-Revalidate）缓存查询结果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CacheLookup<T> {
    /// 命中且未超过软过期阈值（可直接返回，无需刷新）。
    Fresh(T),
    /// 命中但已超过软过期阈值（可先返回旧值，同时后台校验刷新）。
    Stale(T),
    /// 未命中缓存。
    Miss,
}

impl<T> CacheLookup<T> {
    /// 若命中（`Fresh` 或 `Stale`），返回内部值的引用。
    pub fn value(&self) -> Option<&T> {
        match self {
            Self::Fresh(v) | Self::Stale(v) => Some(v),
            Self::Miss => None,
        }
    }

    /// 将命中结果消耗并转为 `Option<T>`。
    pub fn into_value(self) -> Option<T> {
        match self {
            Self::Fresh(v) | Self::Stale(v) => Some(v),
            Self::Miss => None,
        }
    }

    /// 判断是否为 `Fresh` 命中。
    pub fn is_fresh(&self) -> bool {
        matches!(self, Self::Fresh(_))
    }

    /// 判断是否为 `Stale` 命中。
    pub fn is_stale(&self) -> bool {
        matches!(self, Self::Stale(_))
    }

    /// 判断是否为 `Miss`。
    pub fn is_miss(&self) -> bool {
        matches!(self, Self::Miss)
    }
}

/// `metadata_cache` 表中的单条元数据缓存记录。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MetadataEntry {
    /// 缓存主键（如 `modrinth:project:<id>`）。
    pub cache_key: String,
    /// 缓存分类（如 `modrinth:search`、`modrinth:project`）。
    pub category: String,
    /// 序列化的 JSON 或文本载荷。
    pub payload: String,
    /// 可选的 HTTP `ETag` 响应头。
    pub etag: Option<String>,
    /// 可选的 HTTP `Last-Modified` 响应头。
    pub last_modified: Option<String>,
    /// 最近一次拉取或 304 校验成功的 Unix 秒级时间戳。
    pub fetched_at: i64,
    /// 最近一次访问的 Unix 秒级时间戳（供 LRU 淘汰使用）。
    pub last_accessed_at: i64,
    /// 载荷字节大小。
    pub size_bytes: u64,
}

/// `image_cache` 表中的单条图片元数据记录（仅存相对路径与尺寸，不存二进制 BLOB）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImageCacheRecord {
    /// 源 URL 的 SHA-256 十六进制小写摘要。
    pub url_hash: String,
    /// 原始图片 URL。
    pub source_url: String,
    /// 相对于 `images_dir` 的落盘路径（如 `ab/<hash>.webp`）。
    pub rel_path: String,
    /// 转码后的图片宽度（像素）。
    pub width: u32,
    /// 转码后的图片高度（像素）。
    pub height: u32,
    /// 落盘 WebP 文件字节大小。
    pub size_bytes: u64,
    /// 可选的 HTTP `ETag` 响应头。
    pub etag: Option<String>,
    /// 最近一次拉取成功的 Unix 秒级时间戳。
    pub fetched_at: i64,
    /// 最近一次访问的 Unix 秒级时间戳（供 LRU 淘汰使用）。
    pub last_accessed_at: i64,
}

/// 远程缓存占用统计快照。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CacheStats {
    /// 元数据缓存条目数。
    pub metadata_count: u64,
    /// 元数据缓存总字节数。
    pub metadata_bytes: u64,
    /// 图片缓存条目数。
    pub image_count: u64,
    /// 图片缓存总字节数。
    pub image_bytes: u64,
    /// 元数据与图片缓存总占用字节数。
    pub total_bytes: u64,
}

/// 单次 LRU 配额淘汰执行报告。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct EvictionReport {
    /// 被淘汰的元数据条目数量。
    pub evicted_metadata: usize,
    /// 被淘汰的图片条目数量。
    pub evicted_images: usize,
    /// 本次淘汰释放的总字节数。
    pub freed_bytes: u64,
}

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
    pub fn get_metadata(&self, key: &str, soft_ttl: Duration) -> Result<CacheLookup<MetadataEntry>> {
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
                params![key, category, payload, etag, last_modified, now, now, size_bytes],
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

    /// 清空所有元数据与图片缓存记录，并删除 `images_dir` 下的全部缓存文件。
    pub fn clear_all(&self) -> Result<()> {
        {
            let mut conn = self.lock_conn()?;
            let tx = conn.transaction()?;
            tx.execute("DELETE FROM metadata_cache", [])?;
            tx.execute("DELETE FROM image_cache", [])?;
            tx.commit()?;
        }

        if self.images_dir.exists() {
            clear_dir_contents(&self.images_dir)?;
        }
        Ok(())
    }

    /// 按最旧 `last_accessed_at` 跨表（元数据与图片）执行 LRU 淘汰，直至总占用不超过 `max_bytes`。
    ///
    /// 被淘汰的图片记录对应的磁盘文件也会一并删除。
    pub fn evict_to_budget(&self) -> Result<EvictionReport> {
        let (report, files_to_remove) = {
            let mut conn = self.lock_conn()?;
            let total_bytes = query_total_bytes(&conn)?;
            if total_bytes <= self.max_bytes {
                return Ok(EvictionReport::default());
            }

            let mut candidates: Vec<(bool, String, Option<String>, u64)> = Vec::new();
            {
                let mut stmt = conn.prepare(
                    r#"
                    SELECT 0 AS is_image, cache_key AS id, NULL AS rel_path, size_bytes, last_accessed_at
                    FROM metadata_cache
                    UNION ALL
                    SELECT 1 AS is_image, url_hash AS id, rel_path, size_bytes, last_accessed_at
                    FROM image_cache
                    ORDER BY last_accessed_at ASC, id ASC
                    "#,
                )?;
                let rows = stmt.query_map([], |row| {
                    let is_image: i64 = row.get(0)?;
                    let id: String = row.get(1)?;
                    let rel_path: Option<String> = row.get(2)?;
                    let size_bytes: i64 = row.get(3)?;
                    Ok((is_image != 0, id, rel_path, size_bytes.max(0) as u64))
                })?;
                for row in rows {
                    candidates.push(row?);
                }
            }

            let mut remaining = total_bytes;
            let mut metadata_keys = Vec::new();
            let mut image_hashes = Vec::new();
            let mut rel_paths = Vec::new();
            let mut freed_bytes = 0u64;

            for (is_image, id, rel_path, size_bytes) in candidates {
                if remaining <= self.max_bytes {
                    break;
                }
                if is_image {
                    image_hashes.push(id);
                    if let Some(rel) = rel_path {
                        rel_paths.push(rel);
                    }
                } else {
                    metadata_keys.push(id);
                }
                remaining = remaining.saturating_sub(size_bytes);
                freed_bytes = freed_bytes.saturating_add(size_bytes);
            }

            let tx = conn.transaction()?;
            if !metadata_keys.is_empty() {
                let mut stmt = tx.prepare("DELETE FROM metadata_cache WHERE cache_key = ?1")?;
                for key in &metadata_keys {
                    stmt.execute(params![key])?;
                }
            }
            if !image_hashes.is_empty() {
                let mut stmt = tx.prepare("DELETE FROM image_cache WHERE url_hash = ?1")?;
                for hash in &image_hashes {
                    stmt.execute(params![hash])?;
                }
            }
            tx.commit()?;

            let report = EvictionReport {
                evicted_metadata: metadata_keys.len(),
                evicted_images: image_hashes.len(),
                freed_bytes,
            };
            (report, rel_paths)
        };

        for rel in files_to_remove {
            let abs = self.images_dir.join(&rel);
            match fs::remove_file(&abs) {
                Ok(()) => {}
                Err(err) if err.kind() == io::ErrorKind::NotFound => {}
                Err(err) => {
                    warn!(path = %abs.display(), error = %err, "failed to remove evicted cached image file");
                }
            }
        }

        Ok(report)
    }

    /// 扫描 `images_dir` 并清理未被 `image_cache` 表引用的孤儿文件（含残留 `.tmp` 文件）。
    pub fn cleanup_orphan_image_files(&self) -> Result<usize> {
        let referenced: HashSet<String> = {
            let conn = self.lock_conn()?;
            let mut stmt = conn.prepare("SELECT rel_path FROM image_cache")?;
            let rows = stmt.query_map([], |row| row.get::<_, String>(0))?;
            let mut set = HashSet::new();
            for row in rows {
                set.insert(normalize_rel_path(&row?));
            }
            set
        };

        if !self.images_dir.exists() {
            return Ok(0);
        }

        let mut removed = 0usize;
        cleanup_orphans_recursive(&self.images_dir, &self.images_dir, &referenced, &mut removed)?;
        Ok(removed)
    }

    /// 按 `url_hash` 查询 `image_cache` 表中的图片记录。
    pub fn get_image_record(&self, url_hash: &str) -> Result<Option<ImageCacheRecord>> {
        let conn = self.lock_conn()?;
        let record = conn
            .query_row(
                r#"
                SELECT url_hash, source_url, rel_path, width, height,
                       size_bytes, etag, fetched_at, last_accessed_at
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

    /// 写入或更新 `image_cache` 元数据记录，并在超出容量上限时自动执行 LRU 淘汰。
    pub(crate) fn upsert_image_record(&self, record: &ImageCacheRecord) -> Result<()> {
        let should_evict = {
            let conn = self.lock_conn()?;
            conn.execute(
                r#"
                INSERT INTO image_cache (
                    url_hash, source_url, rel_path, width, height,
                    size_bytes, etag, fetched_at, last_accessed_at
                ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
                ON CONFLICT(url_hash) DO UPDATE SET
                    source_url = excluded.source_url,
                    rel_path = excluded.rel_path,
                    width = excluded.width,
                    height = excluded.height,
                    size_bytes = excluded.size_bytes,
                    etag = excluded.etag,
                    fetched_at = excluded.fetched_at,
                    last_accessed_at = excluded.last_accessed_at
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
    fn lock_conn(&self) -> Result<MutexGuard<'_, Connection>> {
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

/// 判断缓存条目在给定 `soft_ttl` 下是否仍处于 `Fresh` 状态。
pub(crate) fn is_fresh(fetched_at: i64, now: i64, soft_ttl: Duration) -> bool {
    if soft_ttl.is_zero() {
        return false;
    }
    let age_secs = now.saturating_sub(fetched_at).max(0) as u64;
    age_secs < soft_ttl.as_secs()
}

/// 查询两张缓存表的总字节占用。
fn query_total_bytes(conn: &Connection) -> Result<u64> {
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
    })
}

/// 清空目录内全部子文件与子目录（保留根目录本身）。
fn clear_dir_contents(dir: &Path) -> Result<()> {
    for entry in fs::read_dir(dir).map_err(|source| ContentError::Io {
        path: dir.to_path_buf(),
        source,
    })? {
        let entry = entry.map_err(|source| ContentError::Io {
            path: dir.to_path_buf(),
            source,
        })?;
        let path = entry.path();
        let file_type = entry.file_type().map_err(|source| ContentError::Io {
            path: path.clone(),
            source,
        })?;
        if file_type.is_dir() {
            fs::remove_dir_all(&path).map_err(|source| ContentError::Io { path, source })?;
        } else {
            fs::remove_file(&path).map_err(|source| ContentError::Io { path, source })?;
        }
    }
    Ok(())
}

/// 递归清理未被引用的孤儿图片文件及空子目录。
fn cleanup_orphans_recursive(
    root: &Path,
    current: &Path,
    referenced: &HashSet<String>,
    removed: &mut usize,
) -> Result<()> {
    for entry in fs::read_dir(current).map_err(|source| ContentError::Io {
        path: current.to_path_buf(),
        source,
    })? {
        let entry = entry.map_err(|source| ContentError::Io {
            path: current.to_path_buf(),
            source,
        })?;
        let path = entry.path();
        let file_type = entry.file_type().map_err(|source| ContentError::Io {
            path: path.clone(),
            source,
        })?;
        if file_type.is_dir() {
            cleanup_orphans_recursive(root, &path, referenced, removed)?;
            // 若子目录已空则顺带清理，忽略非空目录错误
            let _ = fs::remove_dir(&path);
        } else if file_type.is_file() {
            let rel = path
                .strip_prefix(root)
                .ok()
                .map(|p| normalize_rel_path(&p.to_string_lossy()))
                .unwrap_or_default();
            if !referenced.contains(&rel) {
                fs::remove_file(&path).map_err(|source| ContentError::Io { path, source })?;
                *removed += 1;
            }
        }
    }
    Ok(())
}

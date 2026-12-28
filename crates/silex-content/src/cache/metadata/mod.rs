//! 远程元数据与图片索引缓存（`RemoteCache`）：WAL 读写连接分离、内存合并 Touch、诚实统计与图片索引管理。

mod ops;

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use rusqlite::{Connection, OpenFlags, OptionalExtension as _, params};

use crate::cache::counters::UsageCounters;
use crate::cache::schema::{
    BUSY_TIMEOUT_MS, configure_pragmas, configure_read_only_pragmas, normalize_rel_path,
    row_to_image_record, run_migrations, unix_timestamp_secs,
};
use crate::cache::touches::{PendingTouches, flush_pending_touches_inner};
pub(crate) use crate::cache::types::is_fresh;
pub use crate::cache::types::{
    CATEGORY_HASH_MISS, CATEGORY_LOADER_LIST, CATEGORY_PROJECT, CATEGORY_SEARCH, CATEGORY_VERSIONS,
    CacheLookup, CacheStats, CategoryPolicy, DEFAULT_MAX_CACHE_BYTES,
    DEFAULT_MAX_IMAGE_CACHE_BYTES, DEFAULT_MAX_METADATA_CACHE_BYTES, EvictionPriority,
    EvictionReport, HARD_TTL_DEFAULT, HARD_TTL_HASH_MISS, HARD_TTL_LOADER_LIST, HARD_TTL_PROJECT,
    HARD_TTL_SEARCH, HARD_TTL_VERSIONS, ImageCacheRecord, MAX_SINGLE_METADATA_ENTRY_BYTES,
    MAX_VERSIONS_ENTRIES, MetadataEntry, MetadataMeta, MetadataWriteItem, SOFT_TTL_HASH_MISS,
    policy_for_category,
};
use crate::error::{ContentError, Result};

/// 远程缓存核心共享状态（最后一份引用释放时尽力将内存待刷热度写入 SQLite）。
///
/// 字段声明顺序有意将 `read_conn` 置于 `write_conn` 之前：析构时先关闭只读连接、最后关闭写连接，
/// 保证 SQLite 在最后一个读写连接退出时能正常完成 WAL 自动 checkpoint。
#[derive(Debug)]
struct RemoteCacheInner {
    read_conn: Arc<Mutex<Connection>>,
    write_conn: Arc<Mutex<Connection>>,
    counters: Mutex<UsageCounters>,
    pending_touches: Mutex<PendingTouches>,
    db_path: Option<PathBuf>,
    images_dir: PathBuf,
}

impl Drop for RemoteCacheInner {
    fn drop(&mut self) {
        let _ = flush_pending_touches_inner(
            &self.write_conn,
            &self.pending_touches,
            unix_timestamp_secs(),
        );
    }
}

/// 线程安全的远程缓存存储引擎（管理 `remote_cache.db` 与磁盘图片目录配额）。
///
/// 文件模式下采用 SQLite WAL 读写连接分离，所有读接口仅使用只读连接并把访问热度合并在内存中，
/// 避免读路径触发写盘与写锁竞争。
#[derive(Debug, Clone)]
pub struct RemoteCache {
    inner: Arc<RemoteCacheInner>,
    max_bytes: u64,
    max_metadata_bytes: u64,
    max_image_bytes: u64,
}

impl RemoteCache {
    /// 打开或创建指定路径的 `remote_cache.db`，配置 WAL 读写分离连接、执行 Schema 迁移并初始化内存计数器。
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

        let mut write_conn = Connection::open(&db_path)?;
        write_conn.busy_timeout(Duration::from_millis(BUSY_TIMEOUT_MS))?;
        configure_pragmas(&mut write_conn, true)?;
        run_migrations(&mut write_conn)?;
        let counters = UsageCounters::load_from_db(&write_conn)?;

        let read_conn = Connection::open_with_flags(
            &db_path,
            OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )?;
        read_conn.busy_timeout(Duration::from_millis(BUSY_TIMEOUT_MS))?;
        configure_read_only_pragmas(&read_conn)?;

        Ok(Self {
            inner: Arc::new(RemoteCacheInner {
                write_conn: Arc::new(Mutex::new(write_conn)),
                read_conn: Arc::new(Mutex::new(read_conn)),
                counters: Mutex::new(counters),
                pending_touches: Mutex::new(PendingTouches::default()),
                db_path: Some(db_path),
                images_dir,
            }),
            max_bytes,
            max_metadata_bytes: DEFAULT_MAX_METADATA_CACHE_BYTES.min(max_bytes),
            max_image_bytes: DEFAULT_MAX_IMAGE_CACHE_BYTES.min(max_bytes),
        })
    }

    /// 打开内存模式 SQLite 数据库（供单元测试使用，读写回退共享同一连接），图片仍落盘在 `images_dir`。
    pub fn open_in_memory(images_dir: PathBuf, max_bytes: u64) -> Result<Self> {
        fs::create_dir_all(&images_dir).map_err(|source| ContentError::Io {
            path: images_dir.clone(),
            source,
        })?;
        let mut conn = Connection::open_in_memory()?;
        conn.busy_timeout(Duration::from_millis(BUSY_TIMEOUT_MS))?;
        configure_pragmas(&mut conn, false)?;
        run_migrations(&mut conn)?;
        let counters = UsageCounters::load_from_db(&conn)?;
        let shared = Arc::new(Mutex::new(conn));

        Ok(Self {
            inner: Arc::new(RemoteCacheInner {
                write_conn: Arc::clone(&shared),
                read_conn: shared,
                counters: Mutex::new(counters),
                pending_touches: Mutex::new(PendingTouches::default()),
                db_path: None,
                images_dir,
            }),
            max_bytes,
            max_metadata_bytes: DEFAULT_MAX_METADATA_CACHE_BYTES.min(max_bytes),
            max_image_bytes: DEFAULT_MAX_IMAGE_CACHE_BYTES.min(max_bytes),
        })
    }

    /// 自定义元数据与图片的分项容量配额上限（单项目配额不会超过总上限 `max_bytes`）。
    pub fn with_category_budgets(mut self, max_metadata_bytes: u64, max_image_bytes: u64) -> Self {
        self.max_metadata_bytes = max_metadata_bytes.min(self.max_bytes);
        self.max_image_bytes = max_image_bytes.min(self.max_bytes);
        self
    }

    /// 返回图片落盘根目录路径。
    pub fn images_dir(&self) -> &Path {
        &self.inner.images_dir
    }

    /// 返回可选的 SQLite 数据库文件路径（内存模式返回 `None`）。
    pub fn db_path(&self) -> Option<&Path> {
        self.inner.db_path.as_deref()
    }

    /// 返回当前缓存总字节数配额上限。
    pub fn max_bytes(&self) -> u64 {
        self.max_bytes
    }

    /// 返回当前元数据缓存分项字节数配额上限。
    pub fn max_metadata_bytes(&self) -> u64 {
        self.max_metadata_bytes
    }

    /// 返回当前图片缓存分项字节数配额上限。
    pub fn max_image_bytes(&self) -> u64 {
        self.max_image_bytes
    }

    /// 将内存中合并积攒的元数据与图片 LRU 访问热度一次性刷入 SQLite，返回实际更新的行数。
    pub fn flush_pending_touches(&self) -> Result<usize> {
        flush_pending_touches_inner(
            &self.inner.write_conn,
            &self.inner.pending_touches,
            unix_timestamp_secs(),
        )
    }

    /// 查询当前数据库记录的 `PRAGMA user_version` 版本号（走只读连接）。
    pub fn schema_version(&self) -> Result<u32> {
        let conn = self.lock_read_conn()?;
        let version: u32 = conn.query_row("PRAGMA user_version", [], |row| row.get(0))?;
        Ok(version)
    }

    /// 查询当前元数据与图片缓存的占用统计快照（含压缩前后字节数及数据库实际磁盘占用）。
    pub fn stats(&self) -> Result<CacheStats> {
        let counters = self.lock_counters()?;
        let metadata_count = counters.total_metadata_count();
        let metadata_bytes = counters.total_metadata_bytes();
        let metadata_raw_bytes = counters.total_metadata_raw_bytes();
        let image_count = counters.image_count;
        let image_bytes = counters.image_bytes;
        drop(counters);

        let db_disk_bytes = self
            .inner
            .db_path
            .as_deref()
            .map(measure_db_disk_bytes)
            .unwrap_or(0);

        Ok(CacheStats {
            metadata_count,
            metadata_bytes,
            metadata_raw_bytes,
            image_count,
            image_bytes,
            total_bytes: metadata_bytes.saturating_add(image_bytes),
            db_disk_bytes,
            total_disk_bytes: db_disk_bytes.saturating_add(image_bytes),
        })
    }

    /// 按 `url_hash` 查询 `image_cache` 表中的图片记录（走只读连接）。
    pub fn get_image_record(&self, url_hash: &str) -> Result<Option<ImageCacheRecord>> {
        let conn = self.lock_read_conn()?;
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

    /// 在内存中记录图片缓存访问热度（1 小时节流合并，不直接写盘，不获取写连接锁）。
    pub(crate) fn touch_image_accessed(&self, url_hash: &str, now: i64) -> Result<()> {
        let mut touches = self.lock_pending_touches()?;
        touches.record_image(url_hash, now);
        Ok(())
    }

    /// 在收到 HTTP `304 Not Modified` 后于写连接刷新图片缓存记录的 `fetched_at`、`last_accessed_at` 与可选 `etag`。
    pub(crate) fn touch_image_revalidated(&self, url_hash: &str, etag: Option<&str>) -> Result<()> {
        let now = unix_timestamp_secs();
        let conn = self.lock_write_conn()?;
        conn.execute(
            r#"
            UPDATE image_cache
            SET fetched_at = ?2,
                last_accessed_at = ?2,
                etag = COALESCE(?3, etag)
            WHERE url_hash = ?1
            "#,
            params![url_hash, now, etag],
        )?;
        Ok(())
    }

    /// 回写指定图片缓存记录的 `light_backdrop` 判定结果（走写连接）。
    pub(crate) fn update_image_light_backdrop(
        &self,
        url_hash: &str,
        light_backdrop: bool,
    ) -> Result<()> {
        let conn = self.lock_write_conn()?;
        conn.execute(
            "UPDATE image_cache SET light_backdrop = ?2 WHERE url_hash = ?1",
            params![url_hash, i64::from(light_backdrop)],
        )?;
        Ok(())
    }

    /// 写入或更新 `image_cache` 元数据记录，并通过内存计数器判断是否触发高低水位淘汰。
    pub(crate) fn upsert_image_record(&self, record: &ImageCacheRecord) -> Result<()> {
        let should_evict = {
            let conn = self.lock_write_conn()?;
            let old_size: Option<u64> = conn
                .query_row(
                    "SELECT size_bytes FROM image_cache WHERE url_hash = ?1",
                    params![record.url_hash],
                    |row| Ok(row.get::<_, i64>(0)?.max(0) as u64),
                )
                .optional()?;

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

            let mut counters = self.lock_counters()?;
            counters.upsert_image(old_size, record.size_bytes);
            counters.needs_eviction(
                self.max_metadata_bytes,
                self.max_image_bytes,
                self.max_bytes,
            )
        };

        if should_evict {
            let _ = self.evict_to_budget()?;
        }
        Ok(())
    }

    /// 删除指定 `url_hash` 的 `image_cache` 记录（用于磁盘文件丢失后的自愈）。
    pub(crate) fn delete_image_record(&self, url_hash: &str) -> Result<bool> {
        let affected = {
            let conn = self.lock_write_conn()?;
            let old_size: Option<u64> = conn
                .query_row(
                    "SELECT size_bytes FROM image_cache WHERE url_hash = ?1",
                    params![url_hash],
                    |row| Ok(row.get::<_, i64>(0)?.max(0) as u64),
                )
                .optional()?;

            let affected = conn.execute(
                "DELETE FROM image_cache WHERE url_hash = ?1",
                params![url_hash],
            )?;
            if affected > 0
                && let Some(size) = old_size
            {
                let mut counters = self.lock_counters()?;
                counters.remove_image(size);
            }
            affected
        };

        if affected > 0 {
            let mut touches = self.lock_pending_touches()?;
            touches.remove_image(url_hash);
        }
        Ok(affected > 0)
    }

    /// 获取内部写连接互斥锁（严禁与 `lock_read_conn` 同时持有）。
    pub(in crate::cache) fn lock_write_conn(&self) -> Result<MutexGuard<'_, Connection>> {
        self.inner
            .write_conn
            .lock()
            .map_err(|_| ContentError::DatabaseLock)
    }

    /// 获取内部只读连接互斥锁（严禁与 `lock_write_conn` 同时持有）。
    pub(in crate::cache) fn lock_read_conn(&self) -> Result<MutexGuard<'_, Connection>> {
        self.inner
            .read_conn
            .lock()
            .map_err(|_| ContentError::DatabaseLock)
    }

    /// 获取内存分类字节计数器互斥锁（若需同时锁写连接与计数器，必须先锁写连接再锁计数器）。
    pub(in crate::cache) fn lock_counters(&self) -> Result<MutexGuard<'_, UsageCounters>> {
        self.inner
            .counters
            .lock()
            .map_err(|_| ContentError::DatabaseLock)
    }

    /// 获取内存待刷 LRU Touch 聚合器互斥锁（严禁在持有数据库连接锁期间获取）。
    pub(in crate::cache) fn lock_pending_touches(&self) -> Result<MutexGuard<'_, PendingTouches>> {
        self.inner
            .pending_touches
            .lock()
            .map_err(|_| ContentError::DatabaseLock)
    }
}

/// 统计 SQLite 主库及配套 `-wal`、`-shm` 文件的实际磁盘占用字节数之和（不存在按 0 计）。
fn measure_db_disk_bytes(db_path: &Path) -> u64 {
    let mut total = fs::metadata(db_path).map(|m| m.len()).unwrap_or(0);
    for suffix in ["-wal", "-shm"] {
        let mut os = db_path.as_os_str().to_os_string();
        os.push(suffix);
        let len = fs::metadata(Path::new(&os)).map(|m| m.len()).unwrap_or(0);
        total = total.saturating_add(len);
    }
    total
}

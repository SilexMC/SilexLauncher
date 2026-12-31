//! 远程元数据与图片索引缓存（`RemoteCache`）：WAL 读写连接分离、内存合并 Touch 与诚实统计。

mod budget;
mod candidates;
mod eviction;
mod image_ops;
mod maintenance;
mod metadata_ops;

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use rusqlite::{Connection, OpenFlags};

use crate::cache::storage::counters::UsageCounters;
use crate::cache::storage::schema::{
    BUSY_TIMEOUT_MS, configure_pragmas, configure_read_only_pragmas, run_migrations,
};
use crate::cache::storage::touches::{PendingTouches, flush_pending_touches_inner};
use crate::cache::types::{
    CacheStats, DEFAULT_MAX_IMAGE_CACHE_BYTES, DEFAULT_MAX_METADATA_CACHE_BYTES,
};
use crate::error::{ContentError, Result};
use crate::unix_timestamp_secs;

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
        if let Err(err) = flush_pending_touches_inner(
            &self.write_conn,
            &self.pending_touches,
            unix_timestamp_secs(),
        ) {
            tracing::debug!(error = %err, "RemoteCache 析构刷写待落盘访问记录失败");
        }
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
    #[cfg(test)]
    pub(crate) fn with_category_budgets(
        mut self,
        max_metadata_bytes: u64,
        max_image_bytes: u64,
    ) -> Self {
        self.max_metadata_bytes = max_metadata_bytes.min(self.max_bytes);
        self.max_image_bytes = max_image_bytes.min(self.max_bytes);
        self
    }

    /// 返回图片落盘根目录路径。
    pub fn images_dir(&self) -> &Path {
        &self.inner.images_dir
    }

    /// 返回当前缓存总字节数配额上限。
    pub fn max_bytes(&self) -> u64 {
        self.max_bytes
    }

    /// 返回当前元数据缓存分项字节数配额上限。
    pub(crate) fn max_metadata_bytes(&self) -> u64 {
        self.max_metadata_bytes
    }

    /// 返回当前图片缓存分项字节数配额上限。
    pub(crate) fn max_image_bytes(&self) -> u64 {
        self.max_image_bytes
    }

    /// 将内存中合并积攒的元数据与图片 LRU 访问热度一次性刷入 SQLite，返回实际更新的行数。
    pub(crate) fn flush_pending_touches(&self) -> Result<usize> {
        flush_pending_touches_inner(
            &self.inner.write_conn,
            &self.inner.pending_touches,
            unix_timestamp_secs(),
        )
    }

    /// 查询当前数据库记录的 `PRAGMA user_version` 版本号（走只读连接）。
    #[cfg(test)]
    pub(crate) fn schema_version(&self) -> Result<u32> {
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

    /// 获取内部写连接互斥锁（严禁与 `lock_read_conn` 同时持有）。
    pub(crate) fn lock_write_conn(&self) -> Result<MutexGuard<'_, Connection>> {
        self.inner
            .write_conn
            .lock()
            .map_err(|_| ContentError::DatabaseLock)
    }

    /// 获取内部只读连接互斥锁（严禁与 `lock_write_conn` 同时持有）。
    pub(crate) fn lock_read_conn(&self) -> Result<MutexGuard<'_, Connection>> {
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

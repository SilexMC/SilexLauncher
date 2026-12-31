//! 远程缓存维护操作：硬 TTL 过期清理、自适应全量物理回收、全量清空与磁盘孤儿图片回收。

use std::collections::HashSet;
use std::fs;
use std::path::Path;

use rusqlite::params;

use crate::cache::policy::{
    CATEGORY_HASH_MISS, CATEGORY_LOADER_LIST, CATEGORY_PROJECT, CATEGORY_SEARCH, CATEGORY_VERSIONS,
    HARD_TTL_DEFAULT, HARD_TTL_HASH_MISS, HARD_TTL_LOADER_LIST, HARD_TTL_PROJECT, HARD_TTL_SEARCH,
    HARD_TTL_VERSIONS,
};
use crate::cache::remote::RemoteCache;
use crate::cache::storage::schema::{incremental_vacuum_bounded, run_incremental_vacuum};
use crate::error::{ContentError, Result};
use crate::{normalize_slashes, unix_timestamp_secs};

/// 触发维护期全量物理回收的最小空闲页数阈值（1,024 页，约 4 MiB）。
const COMPACT_FREELIST_MIN_PAGES: i64 = 1_024;

impl RemoteCache {
    /// 清空所有元数据与图片缓存记录，执行 `VACUUM` 与 WAL 截断以回缩物理文件体积，
    /// 同步重置内存分类计数器，并删除 `images_dir` 下的全部缓存文件。
    pub fn clear_all(&self) -> Result<()> {
        {
            let mut conn = self.lock_write_conn()?;
            let tx = conn.transaction()?;
            tx.execute("DELETE FROM metadata_cache", [])?;
            tx.execute("DELETE FROM image_cache", [])?;
            tx.commit()?;

            conn.execute_batch("VACUUM;")?;
            if let Err(err) = conn.execute_batch("PRAGMA wal_checkpoint(TRUNCATE);") {
                tracing::debug!(error = %err, "清理缓存后 WAL checkpoint 失败");
            }

            let mut counters = self.lock_counters()?;
            counters.clear();
        }

        {
            let mut touches = self.lock_pending_touches()?;
            touches.clear();
        }

        if self.images_dir().exists() {
            clear_dir_contents(self.images_dir())?;
        }
        Ok(())
    }

    /// 清理超过硬过期时长（硬 TTL）的陈旧元数据条目，覆盖全部已知分类与兜底未知分类，
    /// 并在有删除时同步刷新内存计数器与执行有界增量空间回收。
    ///
    /// 硬 TTL：`modrinth:search` 7 天、`modrinth:versions` 14 天、`modrinth:project` 30 天、
    /// `loader:list` 14 天、`modrinth:hash_miss` 12 小时、兜底未知分类 14 天。
    pub fn prune_expired_metadata(&self) -> Result<usize> {
        let _ = self.flush_pending_touches()?;
        let now = unix_timestamp_secs();
        let search_cutoff = now.saturating_sub(HARD_TTL_SEARCH.as_secs() as i64);
        let versions_cutoff = now.saturating_sub(HARD_TTL_VERSIONS.as_secs() as i64);
        let project_cutoff = now.saturating_sub(HARD_TTL_PROJECT.as_secs() as i64);
        let loader_list_cutoff = now.saturating_sub(HARD_TTL_LOADER_LIST.as_secs() as i64);
        let hash_miss_cutoff = now.saturating_sub(HARD_TTL_HASH_MISS.as_secs() as i64);
        let default_cutoff = now.saturating_sub(HARD_TTL_DEFAULT.as_secs() as i64);

        let conn = self.lock_write_conn()?;
        let deleted = conn.execute(
            r#"
            DELETE FROM metadata_cache
            WHERE (category = ?1 AND fetched_at < ?2)
               OR (category = ?3 AND fetched_at < ?4)
               OR (category = ?5 AND fetched_at < ?6)
               OR (category = ?7 AND fetched_at < ?8)
               OR (category = ?9 AND fetched_at < ?10)
               OR (category NOT IN (?1, ?3, ?5, ?7, ?9) AND fetched_at < ?11)
            "#,
            params![
                CATEGORY_SEARCH,
                search_cutoff,
                CATEGORY_VERSIONS,
                versions_cutoff,
                CATEGORY_PROJECT,
                project_cutoff,
                CATEGORY_LOADER_LIST,
                loader_list_cutoff,
                CATEGORY_HASH_MISS,
                hash_miss_cutoff,
                default_cutoff,
            ],
        )?;

        if deleted > 0 {
            let mut counters = self.lock_counters()?;
            counters.reload_from_db(&conn)?;
            drop(counters);
            incremental_vacuum_bounded(&conn)?;
        }
        Ok(deleted)
    }

    /// 启动/维护期自适应全量物理空间回收：
    /// 当空闲页数 `>= 1,024`（约 4 MiB）或空洞率 `>= 25%` 时，执行 `PRAGMA incremental_vacuum(0)`
    /// 与 `PRAGMA wal_checkpoint(TRUNCATE)` 归还全部空闲页并截断 WAL，返回 `Ok(true)`；否则返回 `Ok(false)`。
    pub fn compact_storage(&self) -> Result<bool> {
        let _ = self.flush_pending_touches()?;
        let conn = self.lock_write_conn()?;
        let freelist: i64 = conn.query_row("PRAGMA freelist_count", [], |row| row.get(0))?;
        let page_count: i64 = conn.query_row("PRAGMA page_count", [], |row| row.get(0))?;

        let high_freelist = freelist >= COMPACT_FREELIST_MIN_PAGES;
        let high_hole_ratio =
            page_count > 0 && freelist > 0 && freelist.saturating_mul(4) >= page_count;
        if !high_freelist && !high_hole_ratio {
            return Ok(false);
        }

        run_incremental_vacuum(&conn, 0)?;
        if let Err(err) = conn.execute_batch("PRAGMA wal_checkpoint(TRUNCATE);") {
            tracing::debug!(error = %err, "空间回收后 WAL checkpoint 失败");
        }
        Ok(true)
    }

    /// 扫描 `images_dir` 并清理未被 `image_cache` 表引用的孤儿文件（含残留 `.tmp` 文件）。
    pub fn cleanup_orphan_image_files(&self) -> Result<usize> {
        let referenced: HashSet<String> = {
            let conn = self.lock_read_conn()?;
            let mut stmt = conn.prepare("SELECT rel_path FROM image_cache")?;
            let rows = stmt.query_map([], |row| row.get::<_, String>(0))?;
            let mut set = HashSet::new();
            for row in rows {
                set.insert(normalize_slashes(&row?));
            }
            set
        };

        if !self.images_dir().exists() {
            return Ok(0);
        }

        let mut removed = 0usize;
        cleanup_orphans_recursive(
            self.images_dir(),
            self.images_dir(),
            &referenced,
            &mut removed,
        )?;
        Ok(removed)
    }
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
            drop(fs::remove_dir(&path));
        } else if file_type.is_file() {
            let rel = path
                .strip_prefix(root)
                .ok()
                .map(|p| normalize_slashes(&p.to_string_lossy()))
                .unwrap_or_default();
            if !referenced.contains(&rel) {
                fs::remove_file(&path).map_err(|source| ContentError::Io { path, source })?;
                *removed += 1;
            }
        }
    }
    Ok(())
}

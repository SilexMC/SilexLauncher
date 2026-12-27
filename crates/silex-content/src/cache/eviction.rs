//! 远程缓存分项/全局 LRU 分批淘汰、硬 TTL 过期清理、全量清空与磁盘孤儿图片回收。

use std::collections::HashSet;
use std::fs;
use std::io;
use std::path::Path;

use rusqlite::{Connection, params};
use tracing::warn;

use crate::cache::metadata::RemoteCache;
use crate::cache::schema::{
    incremental_vacuum, normalize_rel_path, query_usage_bytes, unix_timestamp_secs,
};
use crate::cache::types::{EvictionReport, HARD_TTL_PROJECT, HARD_TTL_SEARCH, HARD_TTL_VERSIONS};
use crate::error::{ContentError, Result};

/// 单批 LRU 淘汰查询条数上限，避免全表读入 Rust 堆内存。
const EVICT_BATCH_LIMIT: i64 = 64;

impl RemoteCache {
    /// 清空所有元数据与图片缓存记录，执行 `VACUUM` 与 WAL 截断以回缩物理文件体积，
    /// 并删除 `images_dir` 下的全部缓存文件。
    pub fn clear_all(&self) -> Result<()> {
        {
            let mut conn = self.lock_conn()?;
            let tx = conn.transaction()?;
            tx.execute("DELETE FROM metadata_cache", [])?;
            tx.execute("DELETE FROM image_cache", [])?;
            tx.commit()?;

            conn.execute_batch("VACUUM;")?;
            let _ = conn.execute_batch("PRAGMA wal_checkpoint(TRUNCATE);");
        }

        if self.images_dir().exists() {
            clear_dir_contents(self.images_dir())?;
        }
        Ok(())
    }

    /// 清理超过硬过期时长（硬 TTL）的陈旧元数据条目，并在有删除时执行增量空间回收。
    /// 硬 TTL：`modrinth:search` 7 天、`modrinth:versions` 14 天、`modrinth:project` 30 天。
    pub fn prune_expired_metadata(&self) -> Result<usize> {
        let now = unix_timestamp_secs();
        let search_cutoff = now.saturating_sub(HARD_TTL_SEARCH.as_secs() as i64);
        let versions_cutoff = now.saturating_sub(HARD_TTL_VERSIONS.as_secs() as i64);
        let project_cutoff = now.saturating_sub(HARD_TTL_PROJECT.as_secs() as i64);
        let conn = self.lock_conn()?;
        let deleted = conn.execute(
            "DELETE FROM metadata_cache
             WHERE (category = 'modrinth:search' AND fetched_at < ?1)
                OR (category = 'modrinth:versions' AND fetched_at < ?2)
                OR (category = 'modrinth:project' AND fetched_at < ?3)",
            params![search_cutoff, versions_cutoff, project_cutoff],
        )?;
        if deleted > 0 {
            incremental_vacuum(&conn)?;
        }
        Ok(deleted)
    }

    /// 按分项配额（元数据 `<= max_metadata_bytes`、图片 `<= max_image_bytes`）与总配额
    ///（`<= max_bytes`）分批执行 LRU 淘汰，淘汰后执行增量空间回收并同步删除被淘汰图片的磁盘文件。
    pub fn evict_to_budget(&self) -> Result<EvictionReport> {
        let max_bytes = self.max_bytes();
        let max_metadata_bytes = self.max_metadata_bytes();
        let max_image_bytes = self.max_image_bytes();

        let (report, files_to_remove) = {
            let mut conn = self.lock_conn()?;
            let (mut meta_bytes, mut img_bytes) = query_usage_bytes(&conn)?;
            if meta_bytes <= max_metadata_bytes
                && img_bytes <= max_image_bytes
                && meta_bytes.saturating_add(img_bytes) <= max_bytes
            {
                return Ok(EvictionReport::default());
            }

            let mut report = EvictionReport::default();
            let mut files_to_remove = Vec::new();

            if meta_bytes > max_metadata_bytes {
                evict_metadata_to_limit(
                    &mut conn,
                    &mut meta_bytes,
                    max_metadata_bytes,
                    &mut report,
                )?;
            }

            if img_bytes > max_image_bytes {
                evict_images_to_limit(
                    &mut conn,
                    &mut img_bytes,
                    max_image_bytes,
                    &mut report,
                    &mut files_to_remove,
                )?;
            }

            if meta_bytes.saturating_add(img_bytes) > max_bytes {
                evict_combined_to_limit(
                    &mut conn,
                    &mut meta_bytes,
                    &mut img_bytes,
                    max_bytes,
                    &mut report,
                    &mut files_to_remove,
                )?;
            }

            if report.evicted_metadata > 0 || report.evicted_images > 0 {
                incremental_vacuum(&conn)?;
            }
            (report, files_to_remove)
        };

        for rel in files_to_remove {
            let abs = self.images_dir().join(&rel);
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

/// 分批淘汰 `metadata_cache` 最旧记录直至占用不超过 `limit`。
fn evict_metadata_to_limit(
    conn: &mut Connection,
    meta_bytes: &mut u64,
    limit: u64,
    report: &mut EvictionReport,
) -> Result<()> {
    while *meta_bytes > limit {
        let batch = fetch_oldest_metadata_batch(conn)?;
        if batch.is_empty() {
            break;
        }
        let mut keys = Vec::new();
        for (key, size_bytes, _) in batch {
            if *meta_bytes <= limit {
                break;
            }
            keys.push(key);
            *meta_bytes = meta_bytes.saturating_sub(size_bytes);
            report.freed_bytes = report.freed_bytes.saturating_add(size_bytes);
        }
        if keys.is_empty() {
            break;
        }
        delete_batch(conn, &keys, &[])?;
        report.evicted_metadata += keys.len();
    }
    Ok(())
}

/// 分批淘汰 `image_cache` 最旧记录直至占用不超过 `limit`。
fn evict_images_to_limit(
    conn: &mut Connection,
    img_bytes: &mut u64,
    limit: u64,
    report: &mut EvictionReport,
    files_to_remove: &mut Vec<String>,
) -> Result<()> {
    while *img_bytes > limit {
        let batch = fetch_oldest_image_batch(conn)?;
        if batch.is_empty() {
            break;
        }
        let mut hashes = Vec::new();
        for (hash, rel_path, size_bytes, _) in batch {
            if *img_bytes <= limit {
                break;
            }
            hashes.push(hash);
            files_to_remove.push(rel_path);
            *img_bytes = img_bytes.saturating_sub(size_bytes);
            report.freed_bytes = report.freed_bytes.saturating_add(size_bytes);
        }
        if hashes.is_empty() {
            break;
        }
        delete_batch(conn, &[], &hashes)?;
        report.evicted_images += hashes.len();
    }
    Ok(())
}

/// 跨表分批二路归并淘汰最旧记录直至总占用不超过 `max_bytes`。
fn evict_combined_to_limit(
    conn: &mut Connection,
    meta_bytes: &mut u64,
    img_bytes: &mut u64,
    max_bytes: u64,
    report: &mut EvictionReport,
    files_to_remove: &mut Vec<String>,
) -> Result<()> {
    while meta_bytes.saturating_add(*img_bytes) > max_bytes {
        let meta_batch = fetch_oldest_metadata_batch(conn)?;
        let img_batch = fetch_oldest_image_batch(conn)?;
        if meta_batch.is_empty() && img_batch.is_empty() {
            break;
        }

        let mut mi = 0usize;
        let mut ii = 0usize;
        let mut keys = Vec::new();
        let mut hashes = Vec::new();

        while meta_bytes.saturating_add(*img_bytes) > max_bytes
            && (mi < meta_batch.len() || ii < img_batch.len())
        {
            let pick_meta = match (meta_batch.get(mi), img_batch.get(ii)) {
                (Some(m), Some(i)) => (m.2, m.0.as_str()) <= (i.3, i.0.as_str()),
                (Some(_), None) => true,
                (None, Some(_)) => false,
                (None, None) => break,
            };
            if pick_meta {
                let (key, size_bytes, _) = &meta_batch[mi];
                mi += 1;
                keys.push(key.clone());
                *meta_bytes = meta_bytes.saturating_sub(*size_bytes);
                report.freed_bytes = report.freed_bytes.saturating_add(*size_bytes);
            } else {
                let (hash, rel_path, size_bytes, _) = &img_batch[ii];
                ii += 1;
                hashes.push(hash.clone());
                files_to_remove.push(rel_path.clone());
                *img_bytes = img_bytes.saturating_sub(*size_bytes);
                report.freed_bytes = report.freed_bytes.saturating_add(*size_bytes);
            }
        }

        if keys.is_empty() && hashes.is_empty() {
            break;
        }
        delete_batch(conn, &keys, &hashes)?;
        report.evicted_metadata += keys.len();
        report.evicted_images += hashes.len();
    }
    Ok(())
}

/// 查询最旧的一批元数据条目 `(cache_key, size_bytes, last_accessed_at)`。
fn fetch_oldest_metadata_batch(conn: &Connection) -> Result<Vec<(String, u64, i64)>> {
    let mut stmt = conn.prepare(
        "SELECT cache_key, size_bytes, last_accessed_at FROM metadata_cache \
         ORDER BY last_accessed_at ASC, cache_key ASC LIMIT ?1",
    )?;
    let rows = stmt.query_map(params![EVICT_BATCH_LIMIT], |row| {
        Ok((
            row.get(0)?,
            row.get::<_, i64>(1)?.max(0) as u64,
            row.get(2)?,
        ))
    })?;
    rows.collect::<rusqlite::Result<Vec<_>>>()
        .map_err(Into::into)
}

/// 查询最旧的一批图片条目 `(url_hash, rel_path, size_bytes, last_accessed_at)`。
fn fetch_oldest_image_batch(conn: &Connection) -> Result<Vec<(String, String, u64, i64)>> {
    let mut stmt = conn.prepare(
        "SELECT url_hash, rel_path, size_bytes, last_accessed_at FROM image_cache \
         ORDER BY last_accessed_at ASC, url_hash ASC LIMIT ?1",
    )?;
    let rows = stmt.query_map(params![EVICT_BATCH_LIMIT], |row| {
        Ok((
            row.get(0)?,
            row.get(1)?,
            row.get::<_, i64>(2)?.max(0) as u64,
            row.get(3)?,
        ))
    })?;
    rows.collect::<rusqlite::Result<Vec<_>>>()
        .map_err(Into::into)
}

/// 在单个事务中批量删除元数据键与图片哈希。
fn delete_batch(
    conn: &mut Connection,
    metadata_keys: &[String],
    image_hashes: &[String],
) -> Result<()> {
    let tx = conn.transaction()?;
    if !metadata_keys.is_empty() {
        let mut stmt = tx.prepare("DELETE FROM metadata_cache WHERE cache_key = ?1")?;
        for key in metadata_keys {
            stmt.execute(params![key])?;
        }
    }
    if !image_hashes.is_empty() {
        let mut stmt = tx.prepare("DELETE FROM image_cache WHERE url_hash = ?1")?;
        for hash in image_hashes {
            stmt.execute(params![hash])?;
        }
    }
    tx.commit()?;
    Ok(())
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

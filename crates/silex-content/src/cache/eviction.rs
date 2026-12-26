//! 远程缓存 LRU 配额淘汰、全量清理与磁盘孤儿图片回收。

use std::collections::HashSet;
use std::fs;
use std::io;
use std::path::Path;

use rusqlite::params;
use tracing::warn;

use crate::cache::metadata::{RemoteCache, query_total_bytes};
use crate::cache::schema::normalize_rel_path;
use crate::cache::types::EvictionReport;
use crate::error::{ContentError, Result};

impl RemoteCache {
    /// 清空所有元数据与图片缓存记录，并删除 `images_dir` 下的全部缓存文件。
    pub fn clear_all(&self) -> Result<()> {
        {
            let mut conn = self.lock_conn()?;
            let tx = conn.transaction()?;
            tx.execute("DELETE FROM metadata_cache", [])?;
            tx.execute("DELETE FROM image_cache", [])?;
            tx.commit()?;
        }

        if self.images_dir().exists() {
            clear_dir_contents(self.images_dir())?;
        }
        Ok(())
    }

    /// 按最旧 `last_accessed_at` 跨表（元数据与图片）执行 LRU 淘汰，直至总占用不超过 `max_bytes`。
    ///
    /// 被淘汰的图片记录对应的磁盘文件也会一并删除。
    pub fn evict_to_budget(&self) -> Result<EvictionReport> {
        let max_bytes = self.max_bytes();
        let (report, files_to_remove) = {
            let mut conn = self.lock_conn()?;
            let total_bytes = query_total_bytes(&conn)?;
            if total_bytes <= max_bytes {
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
                if remaining <= max_bytes {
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

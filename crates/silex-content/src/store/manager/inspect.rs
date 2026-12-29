//! 全局资源库磁盘占用统计与归档内嵌图标安全读取。

use std::collections::HashSet;
use std::fs;
use std::io::Read as _;
use std::path::{Component, Path};

use zip::ZipArchive;

use crate::error::{ContentError, Result};
use crate::store::manager::{LibraryStorageStats, ResourceManager};

/// 单个归档内嵌图标最大读取字节数（512 KiB），防止异常压缩包占用过多内存。
const MAX_ICON_BYTES: usize = 512 * 1024;
/// 仓库内部临时写盘子目录名。
const TEMP_SUBDIR: &str = ".tmp";

impl ResourceManager {
    /// 统计全局 CAS 仓库（`resources/blobs/`）的总占用、已引用数与可回收孤儿字节数。
    pub fn storage_stats(&self) -> Result<LibraryStorageStats> {
        let mut stats = LibraryStorageStats::default();
        let blobs_dir = self.blobs.blobs_dir();
        if !blobs_dir.is_dir() {
            return Ok(stats);
        }

        let active_referenced: HashSet<String> = self
            .index
            .list_active_instance_sha256()?
            .into_iter()
            .map(|sha| sha.trim().to_ascii_lowercase())
            .collect();
        let snapshot_referenced: HashSet<String> = self
            .index
            .list_snapshot_referenced_sha256()?
            .into_iter()
            .map(|sha| sha.trim().to_ascii_lowercase())
            .collect();

        let bucket_entries =
            fs::read_dir(blobs_dir).map_err(|source| ContentError::io(blobs_dir, source))?;
        for bucket_entry in bucket_entries {
            let bucket_entry =
                bucket_entry.map_err(|source| ContentError::io(blobs_dir, source))?;
            let bucket_path = bucket_entry.path();
            let bucket_name = bucket_entry.file_name();
            let Some(bucket_str) = bucket_name.to_str() else {
                continue;
            };
            if bucket_str == TEMP_SUBDIR || !is_hex_len(bucket_str, 2) || !bucket_path.is_dir() {
                continue;
            }

            let file_entries = fs::read_dir(&bucket_path)
                .map_err(|source| ContentError::io(&bucket_path, source))?;
            for file_entry in file_entries {
                let file_entry =
                    file_entry.map_err(|source| ContentError::io(&bucket_path, source))?;
                let path = file_entry.path();
                let file_name = file_entry.file_name();
                let Some(sha256) = file_name.to_str() else {
                    continue;
                };
                if !is_hex_len(sha256, 64) {
                    continue;
                }
                let Ok(meta) = fs::metadata(&path) else {
                    continue;
                };
                if !meta.is_file() {
                    continue;
                }

                let size = meta.len();
                let key = sha256.to_ascii_lowercase();
                stats.total_blobs += 1;
                stats.total_bytes = stats.total_bytes.saturating_add(size);
                if active_referenced.contains(&key) {
                    stats.referenced_blobs += 1;
                } else if snapshot_referenced.contains(&key) {
                    stats.referenced_blobs += 1;
                    stats.snapshot_only_blobs += 1;
                    stats.snapshot_only_bytes = stats.snapshot_only_bytes.saturating_add(size);
                } else {
                    stats.orphan_blobs += 1;
                    stats.orphan_bytes = stats.orphan_bytes.saturating_add(size);
                }
            }
        }

        Ok(stats)
    }

    /// 安全读取指定全局 blob 归档内的图标字节（防路径穿越，上限 512 KiB）。
    pub fn read_blob_icon_bytes(&self, sha256: &str, icon_entry: &str) -> Result<Option<Vec<u8>>> {
        let Some(normalized) = sanitize_archive_icon_entry(icon_entry) else {
            return Ok(None);
        };
        let Some(blob_path) = self.blobs.get_path(sha256)? else {
            return Ok(None);
        };
        let Ok(file) = fs::File::open(&blob_path) else {
            return Ok(None);
        };
        let Ok(mut archive) = ZipArchive::new(file) else {
            return Ok(None);
        };
        let entry_name = if archive.by_name(&normalized).is_ok() {
            normalized
        } else {
            let with_slash = format!("/{normalized}");
            if archive.by_name(&with_slash).is_ok() {
                with_slash
            } else {
                return Ok(None);
            }
        };
        let Ok(entry) = archive.by_name(&entry_name) else {
            return Ok(None);
        };
        let mut buf = Vec::new();
        let read_ok = entry
            .take((MAX_ICON_BYTES + 1) as u64)
            .read_to_end(&mut buf)
            .is_ok();
        if !read_ok || buf.is_empty() || buf.len() > MAX_ICON_BYTES {
            return Ok(None);
        }
        Ok(Some(buf))
    }
}

/// 判断字符串是否恰好为指定长度的纯 ASCII 十六进制字符。
fn is_hex_len(value: &str, expected_len: usize) -> bool {
    value.len() == expected_len && value.bytes().all(|b| b.is_ascii_hexdigit())
}

/// 规范化并校验归档内嵌图标条目路径，仅允许纯相对普通路径段。
fn sanitize_archive_icon_entry(raw: &str) -> Option<String> {
    let mut norm = raw.trim().replace('\\', "/");
    while let Some(rest) = norm.strip_prefix('/').or_else(|| norm.strip_prefix("./")) {
        norm = rest.to_owned();
    }
    if norm.is_empty() || norm.contains(':') || norm.chars().any(char::is_control) {
        return None;
    }
    let mut segments = Vec::new();
    for component in Path::new(&norm).components() {
        match component {
            Component::Normal(seg) => segments.push(seg.to_str()?),
            _ => return None,
        }
    }
    (!segments.is_empty()).then(|| segments.join("/"))
}

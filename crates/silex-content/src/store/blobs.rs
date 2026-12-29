//! XMCL 式全局内容寻址文件仓库（`resources/blobs/<sha256[0..2]>/<sha256>`）。

use std::collections::HashSet;
use std::fs::{self, File};
#[cfg(test)]
use std::io;
use std::io::Read;
use std::path::{Path, PathBuf};

use silex_core::config::StorageLayout;
use uuid::Uuid;

use crate::error::{ContentError, Result};
use crate::store::hash::{
    compute_hashes_from_file, is_hex_len, normalize_sha256, stream_to_temp_and_hash,
};
use crate::store::link::{remove_file_forcing_writable, set_readonly};
use crate::store::model::{BlobHashes, GcReport, StoredBlob};

/// 仓库内部临时写盘子目录名。
const TEMP_SUBDIR: &str = ".tmp";

/// 全局内容寻址文件仓库。
///
/// 所有原始资源文件按 `SHA-256` 前两位分桶存放于 `<blobs_dir>/<sha256[0..2]>/<sha256>`，
/// 落盘采用“同目录临时文件 + `sync_all` + 原子重命名 + 只读属性保护”流程，防止共享内容被原地篡改。
#[derive(Debug, Clone)]
pub(crate) struct BlobStore {
    blobs_dir: PathBuf,
}

impl BlobStore {
    /// 基于指定 `blobs` 目录构造仓库实例。
    pub(crate) fn new(blobs_dir: impl Into<PathBuf>) -> Self {
        Self {
            blobs_dir: blobs_dir.into(),
        }
    }

    /// 基于方案 A [`StorageLayout`] 构造仓库实例（指向 `resources/blobs`）。
    pub(crate) fn from_layout(layout: &StorageLayout) -> Self {
        Self::new(layout.resources_blobs_dir())
    }

    /// 返回底层 `blobs` 根目录。
    pub(crate) fn blobs_dir(&self) -> &Path {
        &self.blobs_dir
    }

    /// 计算指定 SHA-256 在仓库中的分桶规范路径（校验 64 位十六进制以防路径穿越）。
    pub(crate) fn blob_path(&self, sha256: &str) -> Result<PathBuf> {
        let normalized = normalize_sha256(sha256)?;
        let bucket = &normalized[..2];
        Ok(self.blobs_dir.join(bucket).join(&normalized))
    }

    /// 检查指定 SHA-256 对应的 blob 是否已存在于仓库中。
    pub(crate) fn contains(&self, sha256: &str) -> Result<bool> {
        let path = self.blob_path(sha256)?;
        Ok(path.is_file())
    }

    /// 若指定 SHA-256 对应的 blob 存在，则返回其规范路径。
    pub(crate) fn get_path(&self, sha256: &str) -> Result<Option<PathBuf>> {
        let path = self.blob_path(sha256)?;
        if path.is_file() {
            Ok(Some(path))
        } else {
            Ok(None)
        }
    }

    /// 从任意只读字节流单遍计算三哈希并原子写入仓库，重复内容自动去重。
    pub(crate) fn put_reader<R: Read>(&self, reader: &mut R) -> Result<StoredBlob> {
        let tmp_dir = self.blobs_dir.join(TEMP_SUBDIR);
        fs::create_dir_all(&tmp_dir).map_err(|source| io_err(&tmp_dir, source))?;

        let temp_path = tmp_dir.join(format!("{}.part", Uuid::new_v4()));
        let write_result = stream_to_temp_and_hash(reader, &temp_path);
        let hashes = match write_result {
            Ok(hashes) => hashes,
            Err(err) => {
                let _ = remove_file_forcing_writable(&temp_path);
                return Err(err);
            }
        };

        self.finalize_temp_blob(&temp_path, hashes)
    }

    /// 将内存字节切片写入仓库并自动去重。
    #[cfg(test)]
    pub(crate) fn put_bytes(&self, data: &[u8]) -> Result<StoredBlob> {
        let mut cursor = io::Cursor::new(data);
        self.put_reader(&mut cursor)
    }

    /// 将本地文件内容写入仓库（不修改源文件权限；若同内容已存在则跳过拷贝直接去重）。
    pub(crate) fn put_file(&self, source_path: &Path) -> Result<StoredBlob> {
        let hashes = compute_hashes_from_file(source_path)?;
        let target_path = self.blob_path(&hashes.sha256)?;
        if let Ok(meta) = fs::metadata(&target_path)
            && meta.is_file()
            && meta.len() == hashes.size
        {
            set_readonly(&target_path, true)?;
            return Ok(StoredBlob {
                hashes,
                path: target_path,
                deduplicated: true,
            });
        }

        let mut file = File::open(source_path).map_err(|source| io_err(source_path, source))?;
        self.put_reader(&mut file)
    }

    /// 执行孤儿 blob 垃圾回收（GC）。
    ///
    /// 仅当某 blob 不在 `referenced_sha256` 集合中且不存在额外外部硬链接（Unix `nlink > 1`）时才予以清理；
    /// 清理后顺带移除空分桶目录。
    pub(crate) fn collect_garbage(&self, referenced_sha256: &HashSet<String>) -> Result<GcReport> {
        let mut report = GcReport::default();
        if !self.blobs_dir.is_dir() {
            return Ok(report);
        }

        let normalized_refs: HashSet<String> = referenced_sha256
            .iter()
            .map(|item| item.trim().to_ascii_lowercase())
            .collect();

        let bucket_entries =
            fs::read_dir(&self.blobs_dir).map_err(|source| io_err(&self.blobs_dir, source))?;

        for bucket_entry in bucket_entries {
            let bucket_entry = bucket_entry.map_err(|source| io_err(&self.blobs_dir, source))?;
            let bucket_path = bucket_entry.path();
            let bucket_name = bucket_entry.file_name();
            let Some(bucket_str) = bucket_name.to_str() else {
                continue;
            };
            if bucket_str == TEMP_SUBDIR || !is_hex_len(bucket_str, 2) || !bucket_path.is_dir() {
                continue;
            }

            self.gc_bucket(&bucket_path, &normalized_refs, &mut report)?;
        }

        Ok(report)
    }

    /// 将临时落盘文件原子提交到对应分桶位置，并施加只读保护。
    fn finalize_temp_blob(&self, temp_path: &Path, hashes: BlobHashes) -> Result<StoredBlob> {
        let target_path = self.blob_path(&hashes.sha256)?;
        if let Ok(meta) = fs::metadata(&target_path)
            && meta.is_file()
            && meta.len() == hashes.size
        {
            let _ = remove_file_forcing_writable(temp_path);
            set_readonly(&target_path, true)?;
            return Ok(StoredBlob {
                hashes,
                path: target_path,
                deduplicated: true,
            });
        }

        if let Some(bucket_dir) = target_path.parent() {
            fs::create_dir_all(bucket_dir).map_err(|source| io_err(bucket_dir, source))?;
        }

        match fs::rename(temp_path, &target_path) {
            Ok(()) => {
                set_readonly(&target_path, true)?;
                Ok(StoredBlob {
                    hashes,
                    path: target_path,
                    deduplicated: false,
                })
            }
            Err(err) => {
                // 并发写入同一内容时，若目标文件已完整就绪则视为去重成功
                if let Ok(meta) = fs::metadata(&target_path)
                    && meta.is_file()
                    && meta.len() == hashes.size
                {
                    let _ = remove_file_forcing_writable(temp_path);
                    set_readonly(&target_path, true)?;
                    return Ok(StoredBlob {
                        hashes,
                        path: target_path,
                        deduplicated: true,
                    });
                }
                let _ = remove_file_forcing_writable(temp_path);
                Err(io_err(&target_path, err))
            }
        }
    }

    /// 扫描并回收单个两位十六进制分桶目录内的孤儿 blob。
    fn gc_bucket(
        &self,
        bucket_path: &Path,
        normalized_refs: &HashSet<String>,
        report: &mut GcReport,
    ) -> Result<()> {
        let entries = fs::read_dir(bucket_path).map_err(|source| io_err(bucket_path, source))?;
        let mut remaining = 0usize;

        for entry in entries {
            let entry = entry.map_err(|source| io_err(bucket_path, source))?;
            let path = entry.path();
            let file_name = entry.file_name();
            let Some(sha256) = file_name.to_str() else {
                remaining += 1;
                continue;
            };

            let Ok(meta) = fs::metadata(&path) else {
                remaining += 1;
                continue;
            };
            if !meta.is_file() || !is_hex_len(sha256, 64) {
                remaining += 1;
                continue;
            }

            report.scanned_blobs += 1;
            let key = sha256.to_ascii_lowercase();
            if normalized_refs.contains(&key) || has_external_hard_links(&meta) {
                report.skipped_in_use += 1;
                remaining += 1;
                continue;
            }

            let size = meta.len();
            remove_file_forcing_writable(&path)?;
            report.removed_blobs += 1;
            report.freed_bytes += size;
        }

        if remaining == 0 {
            let _ = fs::remove_dir(bucket_path);
        }

        Ok(())
    }
}

/// 判断文件在操作系统层面是否仍存在额外外部硬链接。
fn has_external_hard_links(meta: &fs::Metadata) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt as _;
        meta.nlink() > 1
    }

    #[cfg(not(unix))]
    {
        let _ = meta;
        false
    }
}

/// 包装路径相关的 I/O 错误。
fn io_err(path: &Path, source: std::io::Error) -> ContentError {
    ContentError::Io {
        path: path.to_path_buf(),
        source,
    }
}

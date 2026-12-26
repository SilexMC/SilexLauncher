//! 实例资源编排、XMCL 式自动纳管、启停/移除、全局复用与 GC 闭环。

mod sync;
mod transfer;
mod types;

use std::fs;
use std::io::Read as _;
use std::path::{Component, Path, PathBuf};

use silex_core::instance::InstanceManager;
use silex_core::platform::config::StorageLayout;
use zip::ZipArchive;

use crate::error::{ContentError, Result};
use crate::store::blobs::BlobStore;
use crate::store::index::ResourceIndex;
use crate::store::link::{
    is_disabled_path, link_blob_to_target, set_readonly, toggle_disabled, unlink_resource,
};
use crate::store::model::{
    BlobSearchQuery, GcReport, IndexedBlob, InstanceResourceRef, ResourceKind,
};

pub use types::{
    DuplicateInstanceReport, DuplicateInstanceRequest, ExternalLayoutKind, ImportExternalReport,
    ImportExternalRequest, InstanceResourceView, SyncInstanceReport,
};

/// 参与自动纳管与同步的实例资源目录及对应默认类别。
pub(super) const MANAGED_RESOURCE_DIRS: &[(&str, ResourceKind)] = &[
    ("mods", ResourceKind::Mod),
    ("resourcepacks", ResourceKind::ResourcePack),
    ("shaderpacks", ResourceKind::ShaderPack),
];

/// 单个归档内嵌图标最大读取字节数（512 KiB），防止异常压缩包占用过多内存。
const MAX_ICON_BYTES: usize = 512 * 1024;

/// 全局内容资源库与独立实例资源的统一编排管理器。
#[derive(Debug, Clone)]
pub struct ResourceManager {
    pub(super) layout: StorageLayout,
    pub(super) blobs: BlobStore,
    pub(super) index: ResourceIndex,
    pub(super) instances: InstanceManager,
}

impl ResourceManager {
    /// 基于方案 A [`StorageLayout`] 打开全局资源库与 SQLite 索引。
    pub fn open(layout: StorageLayout) -> Result<Self> {
        let blobs = BlobStore::from_layout(&layout);
        let index = ResourceIndex::from_layout(&layout)?;
        let instances = InstanceManager::new(layout.clone());
        Ok(Self {
            layout,
            blobs,
            index,
            instances,
        })
    }

    /// 基于存储根目录打开资源管理器。
    pub fn from_root(root: impl Into<PathBuf>) -> Result<Self> {
        Self::open(StorageLayout::new(root))
    }

    /// 返回当前绑定的方案 A 路径布局。
    pub fn layout(&self) -> &StorageLayout {
        &self.layout
    }

    /// 返回底层 CAS 文件仓库句柄。
    pub fn blobs(&self) -> &BlobStore {
        &self.blobs
    }

    /// 返回底层 SQLite 索引句柄。
    pub fn index(&self) -> &ResourceIndex {
        &self.index
    }

    /// 返回方案 A 独立实例管理器句柄。
    pub fn instances(&self) -> &InstanceManager {
        &self.instances
    }

    /// 将本地单个文件入库至全局 `blobs/` 并解析元数据写入 `index.db`（不修改源文件）。
    pub fn ingest_file(
        &self,
        source_path: &Path,
        hint_kind: Option<ResourceKind>,
    ) -> Result<(IndexedBlob, bool)> {
        let stored = self.blobs.put_file(source_path)?;
        let indexed =
            self.ensure_blob_indexed(&stored.hashes, &stored.path, source_path, hint_kind)?;
        Ok((indexed, stored.deduplicated))
    }

    /// 列出指定实例已登记的资源视图（合并引用信息与全局元数据）。
    pub fn list_instance_resources(
        &self,
        instance_id: &str,
        kind: Option<ResourceKind>,
    ) -> Result<Vec<InstanceResourceView>> {
        let refs = self.index.list_instance_resources(instance_id, kind)?;
        let mut views = Vec::with_capacity(refs.len());
        for reference in refs {
            let blob = self.index.get_blob_by_sha256(&reference.blob_sha256)?;
            views.push(InstanceResourceView { reference, blob });
        }
        Ok(views)
    }

    /// 按条件检索全局资源库。
    pub fn search_global_blobs(&self, query: &BlobSearchQuery) -> Result<Vec<IndexedBlob>> {
        self.index.search_blobs(query)
    }

    /// 从全局资源库一键复用指定 `sha256` 到目标实例（优先硬链接）。
    pub fn install_from_blob(
        &self,
        instance_id: &str,
        sha256: &str,
        file_name: &str,
        kind: ResourceKind,
    ) -> Result<InstanceResourceRef> {
        let record = self.instances.get(instance_id)?;
        let subdir = kind
            .instance_subdir()
            .ok_or_else(|| ContentError::InvalidMetadata {
                detail: format!("resource kind {kind} has no instance root subdir"),
            })?;
        validate_file_name(file_name)?;

        let blob_path =
            self.blobs
                .get_path(sha256)?
                .ok_or_else(|| ContentError::InvalidMetadata {
                    detail: format!("blob not found in store: {sha256}"),
                })?;

        // 确保 blobs 表存在索引记录，避免硬链接落盘后因外键约束失败残留孤儿文件
        if self.index.get_blob_by_sha256(sha256)?.is_none() {
            let hashes = crate::store::blobs::compute_hashes_from_file(&blob_path)?;
            self.ensure_blob_indexed(&hashes, &blob_path, Path::new(file_name), Some(kind))?;
        }

        let target_path = record.instance_dir.join(subdir).join(file_name);
        let link_mode = link_blob_to_target(&blob_path, &target_path)?;
        let rel_path = format!("{subdir}/{file_name}");
        let entry = InstanceResourceRef {
            instance_id: instance_id.to_owned(),
            relative_path: rel_path,
            blob_sha256: sha256.trim().to_ascii_lowercase(),
            kind,
            enabled: !is_disabled_path(&target_path),
            link_mode,
            updated_at: 0,
        };
        self.index.upsert_instance_resource(&entry)?;
        Ok(entry)
    }

    /// 切换实例内指定资源的启用/禁用状态（增删 `.disabled` 后缀并同步更新索引）。
    pub fn set_resource_enabled(
        &self,
        instance_id: &str,
        relative_path: &str,
        enabled: bool,
    ) -> Result<InstanceResourceRef> {
        let record = self.instances.get(instance_id)?;
        let normalized_old = normalize_rel_path(relative_path)?;
        let existing = self
            .index
            .list_instance_resources(instance_id, None)?
            .into_iter()
            .find(|r| r.relative_path == normalized_old)
            .ok_or_else(|| ContentError::InvalidMetadata {
                detail: format!("instance resource not indexed: {instance_id}/{normalized_old}"),
            })?;

        let old_abs = record.instance_dir.join(&normalized_old);
        let new_abs = toggle_disabled(&old_abs, enabled)?;
        let new_rel = relative_path_from_dir(&record.instance_dir, &new_abs)?;

        let mut updated = existing;
        updated.relative_path = new_rel.clone();
        updated.enabled = enabled;
        updated.updated_at = 0;

        if new_rel != normalized_old {
            self.index
                .remove_instance_resource(instance_id, &normalized_old)?;
        }
        self.index.upsert_instance_resource(&updated)?;
        Ok(updated)
    }

    /// 从指定实例移除单个资源（安全解除硬链接并恢复底层 blob 只读保护，同步删除引用）。
    pub fn remove_resource(&self, instance_id: &str, relative_path: &str) -> Result<bool> {
        let record = self.instances.get(instance_id)?;
        let normalized = normalize_rel_path(relative_path)?;
        let existing = self
            .index
            .list_instance_resources(instance_id, None)?
            .into_iter()
            .find(|r| r.relative_path == normalized);

        let blob_path = match &existing {
            Some(entry) => self.blobs.get_path(&entry.blob_sha256)?,
            None => None,
        };

        let abs_path = record.instance_dir.join(&normalized);
        let unlinked = unlink_resource(&abs_path, blob_path.as_deref())?;
        let removed_ref = self
            .index
            .remove_instance_resource(instance_id, &normalized)?;
        Ok(unlinked || removed_ref)
    }

    /// 删除整个独立实例及其全部资源引用（Windows NTFS 下先安全解除只读硬链接再删目录）。
    pub fn remove_instance(&self, instance_id: &str) -> Result<()> {
        let record = self.instances.get(instance_id)?;
        let refs = self.index.list_instance_resources(instance_id, None)?;
        for entry in &refs {
            let blob_path = self.blobs.get_path(&entry.blob_sha256)?;
            let abs_path = record.instance_dir.join(&entry.relative_path);
            let _ = unlink_resource(&abs_path, blob_path.as_deref());
        }
        self.index.remove_all_instance_resources(instance_id)?;
        clear_readonly_recursive(&record.instance_dir)?;
        self.instances.remove(instance_id)?;
        Ok(())
    }

    /// 执行孤儿资源垃圾回收（GC），同步清理未引用的物理 blob 与 `index.db` 记录。
    pub fn collect_garbage(&self) -> Result<GcReport> {
        let referenced = self.index.list_referenced_sha256()?;
        let orphans = self.index.list_orphan_blobs()?;
        let report = self.blobs.collect_garbage(&referenced)?;

        let mut removed_hashes = Vec::new();
        for orphan in orphans {
            if !self.blobs.contains(&orphan.hashes.sha256)? {
                removed_hashes.push(orphan.hashes.sha256);
            }
        }
        self.index.delete_blobs(&removed_hashes)?;
        Ok(report)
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

/// 递归清除目录内只读标记，确保 Windows `remove_dir_all` 不因残留只读文件失败。
fn clear_readonly_recursive(dir: &Path) -> Result<()> {
    if !dir.is_dir() {
        return Ok(());
    }
    for entry in fs::read_dir(dir).map_err(|source| io_err(dir, source))? {
        let entry = entry.map_err(|source| io_err(dir, source))?;
        let path = entry.path();
        if path.is_dir() {
            clear_readonly_recursive(&path)?;
        } else if path.is_file() {
            let _ = set_readonly(&path, false);
        }
    }
    Ok(())
}

/// 校验单段安全文件名，防止路径穿越、Windows 盘符前缀、控制字符与 NTFS ADS。
pub(crate) fn validate_file_name(file_name: &str) -> Result<()> {
    if file_name.is_empty()
        || file_name.contains('/')
        || file_name.contains('\\')
        || file_name.contains(':')
        || file_name.chars().any(char::is_control)
    {
        return Err(ContentError::InvalidMetadata {
            detail: format!("invalid resource file name: {file_name}"),
        });
    }
    let mut comps = Path::new(file_name).components();
    match (comps.next(), comps.next()) {
        (Some(Component::Normal(_)), None) => Ok(()),
        _ => Err(ContentError::InvalidMetadata {
            detail: format!("invalid resource file name: {file_name}"),
        }),
    }
}

/// 规范化实例相对路径，严格仅放行 `Component::Normal` 且拦截盘符/绝对路径、控制字符与 `..`。
pub(crate) fn normalize_rel_path(rel_path: &str) -> Result<String> {
    let normalized = rel_path.replace('\\', "/");
    let trimmed = normalized.trim_start_matches("./");
    if trimmed.is_empty()
        || trimmed.starts_with('/')
        || trimmed.contains(':')
        || trimmed.chars().any(char::is_control)
    {
        return Err(ContentError::InvalidMetadata {
            detail: format!("invalid instance relative path: {rel_path}"),
        });
    }

    let mut segments = Vec::new();
    for component in Path::new(trimmed).components() {
        match component {
            Component::Normal(seg) => {
                let Some(seg_str) = seg.to_str() else {
                    return Err(ContentError::InvalidMetadata {
                        detail: format!("non-utf8 path segment: {rel_path}"),
                    });
                };
                segments.push(seg_str);
            }
            _ => {
                return Err(ContentError::InvalidMetadata {
                    detail: format!("invalid instance relative path: {rel_path}"),
                });
            }
        }
    }

    if segments.is_empty() {
        return Err(ContentError::InvalidMetadata {
            detail: format!("invalid instance relative path: {rel_path}"),
        });
    }
    Ok(segments.join("/"))
}

/// 计算目标绝对路径相对于实例根目录的规范 `/` 分隔路径。
fn relative_path_from_dir(base_dir: &Path, target: &Path) -> Result<String> {
    let rel = target
        .strip_prefix(base_dir)
        .map_err(|_| ContentError::InvalidMetadata {
            detail: format!("path escapes instance dir: {}", target.display()),
        })?;
    Ok(rel.to_string_lossy().replace('\\', "/"))
}

/// 包装路径相关的 I/O 错误。
pub(super) fn io_err(path: &Path, source: std::io::Error) -> ContentError {
    ContentError::Io {
        path: path.to_path_buf(),
        source,
    }
}

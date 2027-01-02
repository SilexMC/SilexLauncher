//! 实例目录扫描、XMCL 式自动纳管与原地硬链接去重实现。

use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::ErrorKind;
use std::path::Path;

use crate::error::{ContentError, Result};
use crate::store::hash::compute_hashes_from_file;
use crate::store::link::{is_disabled_path, link_blob_to_target};
use crate::store::manager::{
    MANAGED_RESOURCE_DIRS, ResourceManager, SyncInstanceReport, normalize_rel_path,
};
use crate::store::metadata::parse_metadata_from_path_with_name;
use crate::store::model::{
    BlobHashes, IndexedBlob, InstanceResourceRef, LinkMode, ResourceKind, StoredBlob,
};

#[derive(Clone, Copy)]
struct IngestFileSpec<'a> {
    instance_id: &'a str,
    file_path: &'a Path,
    rel_path: &'a str,
    default_kind: ResourceKind,
    existing_ref: Option<&'a InstanceResourceRef>,
}

impl ResourceManager {
    /// 扫描指定实例的 `mods/`、`resourcepacks/`、`shaderpacks/` 并执行 XMCL 式自动纳管。
    ///
    /// - 全局库已有同内容但当前文件尚未建立硬链接时，原地替换为硬链接去重；
    /// - 全局库尚无该内容时，先写入 `blobs/` 再原地替换为硬链接，避免双倍磁盘占用；
    /// - 磁盘已不存在的旧记录会从 `index.db` 中清理。
    pub fn sync_instance(&self, instance_id: &str) -> Result<SyncInstanceReport> {
        let record = self.instances.get(instance_id)?;
        let existing_refs: HashMap<String, InstanceResourceRef> = self
            .index
            .list_instance_resources(instance_id, None)?
            .into_iter()
            .map(|r| (r.relative_path.clone(), r))
            .collect();

        let mut report = SyncInstanceReport::default();
        let mut seen_paths = HashSet::new();

        for &(subdir, default_kind) in MANAGED_RESOURCE_DIRS {
            let dir_path = record.instance_dir.join(subdir);
            let entries = match fs::read_dir(&dir_path) {
                Ok(entries) => entries,
                Err(err) if err.kind() == ErrorKind::NotFound => continue,
                Err(source) => return Err(ContentError::io(&dir_path, source)),
            };

            for entry in entries {
                let entry = entry.map_err(|source| ContentError::io(&dir_path, source))?;
                let file_path = entry.path();
                if !is_scannable_resource_file(&file_path) {
                    continue;
                }
                let Some(file_name) = file_path.file_name().and_then(|n| n.to_str()) else {
                    continue;
                };
                let rel_path = format!("{subdir}/{file_name}");
                report.scanned_files += 1;

                self.ingest_and_relink_instance_file(
                    IngestFileSpec {
                        instance_id,
                        file_path: &file_path,
                        rel_path: &rel_path,
                        default_kind,
                        existing_ref: existing_refs.get(&rel_path),
                    },
                    &mut report,
                )?;
                seen_paths.insert(rel_path);
            }
        }

        for (rel_path, old_ref) in existing_refs {
            if is_managed_subdir_kind(old_ref.kind)
                && !seen_paths.contains(&rel_path)
                && self
                    .index
                    .remove_instance_resource(instance_id, &rel_path)?
            {
                report.removed_stale += 1;
            }
        }

        Ok(report)
    }

    /// 处理单个扫描到的实例文件：计算摘要、入库/去重、原地硬链接与索引落盘。
    fn ingest_and_relink_instance_file(
        &self,
        spec: IngestFileSpec<'_>,
        report: &mut SyncInstanceReport,
    ) -> Result<()> {
        let IngestFileSpec {
            instance_id,
            file_path,
            rel_path,
            default_kind,
            existing_ref,
        } = spec;
        let enabled = !is_disabled_path(file_path);

        // 快速路径：文件已与仓库内只读 blob 建立硬链接且元数据有效时，跳过全量三哈希计算与冗余写库
        if let Some(prev) = existing_ref
            && prev.link_mode == LinkMode::HardLink
            && let Ok(blob_path) = self.blobs.blob_path(&prev.blob_sha256)
            && blob_path.is_file()
            && is_already_linked_to_blob(file_path, &blob_path)
            && let Some(indexed) = self.index.get_blob_by_sha256(&prev.blob_sha256)?
            && !needs_metadata_reparse(&indexed, Some(default_kind))
        {
            let next_kind = effective_kind(indexed.metadata.kind, default_kind);
            if prev.kind != next_kind || prev.enabled != enabled {
                let updated = InstanceResourceRef {
                    instance_id: instance_id.to_owned(),
                    relative_path: rel_path.to_owned(),
                    blob_sha256: indexed.hashes.sha256,
                    kind: next_kind,
                    enabled,
                    link_mode: LinkMode::HardLink,
                    updated_at: 0,
                };
                self.index.upsert_instance_resource(&updated)?;
            }
            report.already_linked += 1;
            return Ok(());
        }

        let hashes = compute_hashes_from_file(file_path)?;

        if let Some(prev) = existing_ref
            && prev.blob_sha256 == hashes.sha256
            && prev.link_mode == LinkMode::HardLink
            && self.blobs.contains(&hashes.sha256)?
            && is_already_linked_to_blob(file_path, &self.blobs.blob_path(&hashes.sha256)?)
        {
            let blob_path = self.blobs.blob_path(&hashes.sha256)?;
            let indexed =
                self.ensure_blob_indexed(&hashes, &blob_path, file_path, Some(default_kind))?;
            let updated = InstanceResourceRef {
                instance_id: instance_id.to_owned(),
                relative_path: rel_path.to_owned(),
                blob_sha256: indexed.hashes.sha256,
                kind: effective_kind(indexed.metadata.kind, default_kind),
                enabled,
                link_mode: LinkMode::HardLink,
                updated_at: 0,
            };
            self.index.upsert_instance_resource(&updated)?;
            report.already_linked += 1;
            return Ok(());
        }

        let stored = self.blobs.put_file(file_path)?;
        let indexed =
            self.ensure_blob_indexed(&stored.hashes, &stored.path, file_path, Some(default_kind))?;
        let link_mode = link_blob_to_target(&stored.path, file_path)?;

        let entry = InstanceResourceRef {
            instance_id: instance_id.to_owned(),
            relative_path: rel_path.to_owned(),
            blob_sha256: stored.hashes.sha256,
            kind: effective_kind(indexed.metadata.kind, default_kind),
            enabled,
            link_mode,
            updated_at: 0,
        };
        self.index.upsert_instance_resource(&entry)?;

        if stored.deduplicated {
            report.deduplicated += 1;
        } else {
            report.ingested_new += 1;
        }
        if link_mode == LinkMode::CopiedFallback {
            report.copied_fallback += 1;
        }
        Ok(())
    }

    /// 确保已落盘的 blob 解析元数据写入 `index.db`，并可选写入 Modrinth 项目/版本映射缓存。
    pub(crate) fn register_stored_blob(
        &self,
        stored: &StoredBlob,
        display_name_hint: &Path,
        hint_kind: Option<ResourceKind>,
        modrinth: Option<(&str, &str)>,
    ) -> Result<IndexedBlob> {
        let mut indexed =
            self.ensure_blob_indexed(&stored.hashes, &stored.path, display_name_hint, hint_kind)?;
        if let Some((project_id, version_id)) = modrinth {
            self.index.update_modrinth_cache(
                &stored.hashes.sha256,
                Some(project_id),
                Some(version_id),
            )?;
            if let Some(refreshed) = self.index.get_blob_by_sha256(&stored.hashes.sha256)? {
                indexed = refreshed;
            }
        }
        Ok(indexed)
    }

    /// 将仓库内指定 SHA-256 的 blob 硬链接挂载至实例内的任意合法相对路径（如 `mods/a.jar` 或 `saves/<world>/datapacks/b.zip`）。
    pub(crate) fn link_blob_to_relative_path(
        &self,
        instance_id: &str,
        sha256: &str,
        relative_path: &str,
        kind: ResourceKind,
    ) -> Result<InstanceResourceRef> {
        let record = self.instances.get(instance_id)?;
        let normalized_rel = normalize_rel_path(relative_path)?;
        let blob_path =
            self.blobs
                .get_path(sha256)?
                .ok_or_else(|| ContentError::InvalidMetadata {
                    detail: format!("blob not found in store: {sha256}"),
                })?;

        if self.index.get_blob_by_sha256(sha256)?.is_none() {
            let hashes = compute_hashes_from_file(&blob_path)?;
            self.ensure_blob_indexed(&hashes, &blob_path, Path::new(&normalized_rel), Some(kind))?;
        }

        let target_path = record.instance_dir.join(&normalized_rel);
        let link_mode = link_blob_to_target(&blob_path, &target_path)?;
        let entry = InstanceResourceRef {
            instance_id: instance_id.to_owned(),
            relative_path: normalized_rel,
            blob_sha256: sha256.trim().to_ascii_lowercase(),
            kind,
            enabled: !is_disabled_path(&target_path),
            link_mode,
            updated_at: 0,
        };
        self.index.upsert_instance_resource(&entry)?;
        Ok(entry)
    }

    /// 确保指定 blob 已在 `index.db` 中建立元数据索引（若已有旧记录存在异常则自动重解析纠偏）。
    pub(super) fn ensure_blob_indexed(
        &self,
        hashes: &BlobHashes,
        blob_path: &Path,
        display_source_path: &Path,
        hint_kind: Option<ResourceKind>,
    ) -> Result<IndexedBlob> {
        let existing = match self.index.get_blob_by_sha256(&hashes.sha256)? {
            Some(record) if !needs_metadata_reparse(&record, hint_kind) => return Ok(record),
            other => other,
        };

        let display_file_name = display_source_path
            .file_name()
            .and_then(|name| name.to_str())
            .filter(|name| !name.trim().is_empty())
            .unwrap_or_else(|| {
                blob_path
                    .file_name()
                    .and_then(|name| name.to_str())
                    .unwrap_or("unknown")
            });
        let parse_target = if display_source_path.is_file() {
            display_source_path
        } else {
            blob_path
        };
        let mut metadata = parse_metadata_from_path_with_name(parse_target, display_file_name);
        if (metadata.kind == ResourceKind::Unknown
            || (hint_kind == Some(ResourceKind::Mod)
                && matches!(
                    metadata.kind,
                    ResourceKind::ResourcePack | ResourceKind::DataPack
                )))
            && let Some(hint) = hint_kind
        {
            metadata.kind = hint;
        }

        if let Some(prev) = existing {
            if prev.metadata == metadata {
                return Ok(prev);
            }
            let updated = IndexedBlob {
                hashes: hashes.clone(),
                metadata,
                modrinth_project_id: prev.modrinth_project_id,
                modrinth_version_id: prev.modrinth_version_id,
                created_at: prev.created_at,
                updated_at: 0,
            };
            self.index.upsert_blob(&updated)?;
            return Ok(self
                .index
                .get_blob_by_sha256(&hashes.sha256)?
                .unwrap_or(updated));
        }

        let record = IndexedBlob {
            hashes: hashes.clone(),
            metadata,
            modrinth_project_id: None,
            modrinth_version_id: None,
            created_at: 0,
            updated_at: 0,
        };
        self.index.upsert_blob(&record)?;
        Ok(self
            .index
            .get_blob_by_sha256(&hashes.sha256)?
            .unwrap_or(record))
    }
}

/// 判断路径是否为应纳入自动纳管的普通资源文件（跳过目录与内部临时文件）。
pub(super) fn is_scannable_resource_file(path: &Path) -> bool {
    if !path.is_file() {
        return false;
    }
    let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
        return false;
    };
    !name.starts_with(".silex-") && !name.ends_with(".tmp") && !name.ends_with(".part")
}

/// 合并解析类别与目录默认类别。
pub(super) fn effective_kind(parsed: ResourceKind, default_kind: ResourceKind) -> ResourceKind {
    if parsed == ResourceKind::Unknown || default_kind == ResourceKind::Mod {
        default_kind
    } else {
        parsed
    }
}

/// 判断已入库 blob 的历史元数据是否需要重新解析纠偏（如标题退化为 SHA-256 或 `mods/` 误判为资源包）。
fn needs_metadata_reparse(existing: &IndexedBlob, hint_kind: Option<ResourceKind>) -> bool {
    let name_is_sha256 = existing
        .metadata
        .name
        .eq_ignore_ascii_case(&existing.hashes.sha256);
    let kind_mismatch_mod =
        hint_kind == Some(ResourceKind::Mod) && existing.metadata.kind != ResourceKind::Mod;
    let unknown_kind = existing.metadata.kind == ResourceKind::Unknown;
    name_is_sha256 || kind_mismatch_mod || unknown_kind
}

/// 判断资源类别是否属于实例根下自动扫描的三大目录。
fn is_managed_subdir_kind(kind: ResourceKind) -> bool {
    matches!(
        kind,
        ResourceKind::Mod | ResourceKind::ResourcePack | ResourceKind::ShaderPack
    )
}

/// 判断目标文件是否已与底层 blob 共享硬链接。
fn is_already_linked_to_blob(target_path: &Path, blob_path: &Path) -> bool {
    let (Ok(target_meta), Ok(blob_meta)) = (fs::metadata(target_path), fs::metadata(blob_path))
    else {
        return false;
    };
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt as _;
        target_meta.dev() == blob_meta.dev() && target_meta.ino() == blob_meta.ino()
    }
    #[cfg(not(unix))]
    {
        target_meta.len() == blob_meta.len()
            && target_meta.permissions().readonly()
            && target_meta.modified().ok() == blob_meta.modified().ok()
    }
}

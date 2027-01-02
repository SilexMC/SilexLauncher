//! 基于硬链接的实例快速复制与外部 `.minecraft` / PCL / HMCL 目录导入。

use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use silex_core::instance::{CreateInstanceRequest, INSTANCE_MANIFEST_FILE_NAME};

use crate::error::{ContentError, Result};
use crate::store::link::{is_disabled_path, link_blob_to_target};
use crate::store::manager::probe::validate_icon_file;
use crate::store::manager::sync::{effective_kind, is_scannable_resource_file};
use crate::store::manager::{
    DuplicateInstanceReport, DuplicateInstanceRequest, ExternalLayoutKind, ImportExternalReport,
    ImportExternalRequest, MANAGED_RESOURCE_DIRS, ResourceManager,
};
use crate::store::model::{InstanceResourceRef, LinkMode};

/// 复制或导入时始终跳过的顶层目录名（运行态缓存、共享资产或由硬链接引擎独立处理的目录）。
const SKIPPED_TOP_DIRS: &[&str] = &[
    "mods",
    "resourcepacks",
    "shaderpacks",
    "logs",
    "natives",
    "crash-reports",
    "assets",
    "libraries",
    "versions",
    "runtimes",
    "webcache",
    "webcache2",
];

/// 复制或导入时跳过的顶层文件名（实例清单、外部启动器元数据与临时文件）。
const SKIPPED_TOP_FILES: &[&str] = &[
    INSTANCE_MANIFEST_FILE_NAME,
    "launcher_profiles.json",
    "mmc-pack.json",
    "instance.cfg",
    "profile.json",
    "pcl.ini",
    "hmclversion.cfg",
];

impl ResourceManager {
    /// 基于硬链接快速复制一个已有独立实例。
    ///
    /// 先对源实例执行自动纳管同步，再将全部托管资源以零空间硬链接挂载至新实例，
    /// 同时复制 `config/`、`options.txt` 等独占配置文件（`saves/` 由 `include_saves` 控制）。
    pub fn duplicate_instance(
        &self,
        source_id: &str,
        req: DuplicateInstanceRequest,
    ) -> Result<DuplicateInstanceReport> {
        let source = self.instances.get(source_id)?;
        self.sync_instance(source_id)?;

        let mut create_req = CreateInstanceRequest::new(req.new_name, source.manifest.mc_version)
            .with_loader(source.manifest.loader);
        create_req.icon_path = source.manifest.icon_path;
        create_req.overrides = source.manifest.overrides;
        create_req.custom_id = req.custom_id;

        let target = self.instances.create(create_req)?;
        let source_refs = self.index.list_instance_resources(source_id, None)?;

        let mut linked_resources = 0usize;
        let mut copied_fallback_resources = 0usize;
        let mut new_refs = Vec::with_capacity(source_refs.len());
        for entry in source_refs {
            let Some(blob_path) = self.blobs.get_path(&entry.blob_sha256)? else {
                continue;
            };
            let dest_path = target.instance_dir.join(&entry.relative_path);
            let link_mode = link_blob_to_target(&blob_path, &dest_path)?;

            new_refs.push(InstanceResourceRef {
                instance_id: target.manifest.id.clone(),
                relative_path: entry.relative_path,
                blob_sha256: entry.blob_sha256,
                kind: entry.kind,
                enabled: entry.enabled,
                link_mode,
                updated_at: 0,
            });

            match link_mode {
                LinkMode::HardLink => linked_resources += 1,
                LinkMode::CopiedFallback => copied_fallback_resources += 1,
            }
        }
        self.index.upsert_instance_resources_batch(&new_refs)?;

        let copied_exclusive_files = copy_exclusive_content(
            &source.instance_dir,
            &target.instance_dir,
            req.include_saves,
        )?;

        Ok(DuplicateInstanceReport {
            instance: target,
            linked_resources,
            copied_fallback_resources,
            copied_exclusive_files,
        })
    }

    /// 导入外部 `.minecraft` / PCL / HMCL 目录为方案 A 独立实例。
    ///
    /// 独占配置文件（`config/`、`options.txt`、`servers.dat` 及可选 `saves/`）以独立副本迁入，
    /// `mods/`、`resourcepacks/`、`shaderpacks/` 下的资源自动纳管进全局仓库并硬链接到新实例。
    pub fn import_external_instance(
        &self,
        req: ImportExternalRequest,
    ) -> Result<ImportExternalReport> {
        if !req.source_dir.is_dir() {
            return Err(ContentError::Io {
                path: req.source_dir,
                source: std::io::Error::new(
                    ErrorKind::NotFound,
                    "external source directory does not exist",
                ),
            });
        }

        let detected_layout = req
            .detected_layout
            .unwrap_or_else(|| detect_external_layout(&req.source_dir));
        let mut create_req =
            CreateInstanceRequest::new(req.name, req.mc_version).with_loader(req.loader);
        create_req.custom_id = req.custom_id;

        let mut target = self.instances.create(create_req)?;
        let copied_exclusive_files =
            copy_exclusive_content(&req.source_dir, &target.instance_dir, req.include_saves)?;

        if let Some(src_icon) = req.icon_path.as_deref()
            && let Some(ext) = validate_icon_file(src_icon)
        {
            let file_name = format!("icon.{ext}");
            let dest_icon = target.instance_dir.join(&file_name);
            fs::copy(src_icon, &dest_icon)
                .map_err(|source| ContentError::io(&dest_icon, source))?;
            target = self
                .instances
                .update_icon(&target.manifest.id, Some(PathBuf::from(file_name)))?;
        }

        let mut ingested_new = 0usize;
        let mut deduplicated = 0usize;
        let mut copied_fallback = 0usize;

        for &(subdir, default_kind) in MANAGED_RESOURCE_DIRS {
            let src_subdir = req.source_dir.join(subdir);
            let entries = match fs::read_dir(&src_subdir) {
                Ok(entries) => entries,
                Err(err) if err.kind() == ErrorKind::NotFound => continue,
                Err(source) => return Err(ContentError::io(&src_subdir, source)),
            };

            for entry in entries {
                let entry = entry.map_err(|source| ContentError::io(&src_subdir, source))?;
                let src_file = entry.path();
                if !is_scannable_resource_file(&src_file) {
                    continue;
                }
                let Some(file_name) = src_file.file_name().and_then(|n| n.to_str()) else {
                    continue;
                };

                let stored = self.blobs.put_file(&src_file)?;
                let indexed = self.ensure_blob_indexed(
                    &stored.hashes,
                    &stored.path,
                    &src_file,
                    Some(default_kind),
                )?;

                let dest_file = target.instance_dir.join(subdir).join(file_name);
                let link_mode = link_blob_to_target(&stored.path, &dest_file)?;
                let rel_path = format!("{subdir}/{file_name}");

                let ref_entry = InstanceResourceRef {
                    instance_id: target.manifest.id.clone(),
                    relative_path: rel_path,
                    blob_sha256: stored.hashes.sha256,
                    kind: effective_kind(indexed.metadata.kind, default_kind),
                    enabled: !is_disabled_path(&dest_file),
                    link_mode,
                    updated_at: 0,
                };
                self.index.upsert_instance_resource(&ref_entry)?;

                if stored.deduplicated {
                    deduplicated += 1;
                } else {
                    ingested_new += 1;
                }
                if link_mode == LinkMode::CopiedFallback {
                    copied_fallback += 1;
                }
            }
        }

        Ok(ImportExternalReport {
            instance: target,
            detected_layout,
            ingested_new,
            deduplicated,
            copied_fallback,
            copied_exclusive_files,
        })
    }
}

/// 自动识别外部目录属于标准 `.minecraft`、PCL/HMCL 隔离版本目录还是通用目录。
fn detect_external_layout(source_dir: &Path) -> ExternalLayoutKind {
    if source_dir.join("versions").is_dir() && source_dir.join("assets").is_dir() {
        return ExternalLayoutKind::StandardMinecraft;
    }
    if let Some(dir_name) = source_dir.file_name().and_then(|n| n.to_str())
        && source_dir.join(format!("{dir_name}.json")).is_file()
    {
        return ExternalLayoutKind::PclOrHmclVersionDir;
    }
    ExternalLayoutKind::GenericDirectory
}

/// 复制源目录下的独占配置与可选存档目录至目标实例，跳过托管资源目录与运行态缓存。
fn copy_exclusive_content(
    source_dir: &Path,
    target_dir: &Path,
    include_saves: bool,
) -> Result<usize> {
    let mut copied_files = 0usize;
    let dir_name = source_dir
        .file_name()
        .and_then(|n| n.to_str())
        .map(str::to_owned);
    let entries =
        fs::read_dir(source_dir).map_err(|source| ContentError::io(source_dir, source))?;

    for entry in entries {
        let entry = entry.map_err(|source| ContentError::io(source_dir, source))?;
        let file_type = entry
            .file_type()
            .map_err(|source| ContentError::io(entry.path(), source))?;
        if file_type.is_symlink() {
            continue;
        }
        let src_path = entry.path();
        let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
            continue;
        };
        let lower = name.to_ascii_lowercase();

        if file_type.is_dir() {
            if SKIPPED_TOP_DIRS.contains(&lower.as_str()) {
                continue;
            }
            if lower == "saves" && !include_saves {
                continue;
            }
            copied_files += copy_dir_recursive(&src_path, &target_dir.join(&name))?;
        } else if file_type.is_file() {
            if SKIPPED_TOP_FILES.contains(&lower.as_str())
                || name.starts_with(".silex-")
                || name.ends_with(".tmp")
            {
                continue;
            }
            // 跳过 PCL / HMCL 版本目录顶层的版本清单与客户端核心 jar，避免冗余拷贝大体积运行文件
            if let Some(ref dn) = dir_name
                && (name == format!("{dn}.json") || name == format!("{dn}.jar"))
            {
                continue;
            }
            let dest_path = target_dir.join(&name);
            fs::copy(&src_path, &dest_path)
                .map_err(|source| ContentError::io(&dest_path, source))?;
            copied_files += 1;
        }
    }

    Ok(copied_files)
}

/// 递归复制普通目录及其内部文件（跳过符号链接以防循环）。
fn copy_dir_recursive(src_dir: &Path, dest_dir: &Path) -> Result<usize> {
    fs::create_dir_all(dest_dir).map_err(|source| ContentError::io(dest_dir, source))?;
    let mut copied = 0usize;
    let entries = fs::read_dir(src_dir).map_err(|source| ContentError::io(src_dir, source))?;

    for entry in entries {
        let entry = entry.map_err(|source| ContentError::io(src_dir, source))?;
        let file_type = entry
            .file_type()
            .map_err(|source| ContentError::io(entry.path(), source))?;
        if file_type.is_symlink() {
            continue;
        }
        let src_path = entry.path();
        let dest_path = dest_dir.join(entry.file_name());
        if file_type.is_dir() {
            copied += copy_dir_recursive(&src_path, &dest_path)?;
        } else if file_type.is_file() {
            fs::copy(&src_path, &dest_path)
                .map_err(|source| ContentError::io(&dest_path, source))?;
            copied += 1;
        }
    }

    Ok(copied)
}

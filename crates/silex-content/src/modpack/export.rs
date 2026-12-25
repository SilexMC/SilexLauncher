//! 标准 `.mrpack` 整合包瘦身导出引擎（命中 Modrinth 自动写远程下载条目）。

use std::collections::{BTreeMap, HashMap};
use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use silex_core::CoreError;
use silex_core::instance::{INSTANCE_MANIFEST_FILE_NAME, LoaderKind};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;
use zip::ZipWriter;
use zip::write::SimpleFileOptions;

use crate::error::{ContentError, Result};
use crate::modpack::extract::validate_mrpack_entry_path;
use crate::modpack::model::{
    ExportIncludeOptions, MRPACK_INDEX_FILE_NAME, MrpackExportOptions, MrpackExportReport,
    MrpackFile, MrpackFileEnv, MrpackHashes, MrpackIndex,
};
use crate::modrinth::client::ModrinthClient;
use crate::modrinth::model::{HashAlgorithmKind, ProjectVersion};
use crate::store::link::remove_file_forcing_writable;
use crate::store::manager::{InstanceResourceView, ResourceManager};
use crate::store::model::ResourceKind;

/// 导出时始终跳过的顶层运行态/临时目录。
const EXCLUDED_DIRS: &[&str] = &["logs", "natives", "crash-reports", "webcache", "webcache2"];

/// 将指定方案 A 独立实例导出为标准 `.mrpack` 文件（原子落盘）。
pub async fn export_mrpack(
    instance_id: &str,
    output_path: &Path,
    resources: &ResourceManager,
    modrinth_client: Option<&ModrinthClient>,
    options: &MrpackExportOptions,
    cancel: CancellationToken,
) -> Result<MrpackExportReport> {
    if cancel.is_cancelled() {
        return Err(ContentError::Core(CoreError::Cancelled));
    }

    let inst = resources.instances().get(instance_id)?;
    let _ = resources.sync_instance(instance_id)?;
    let views = resources.list_instance_resources(instance_id, None)?;

    let selected_views: Vec<InstanceResourceView> = views
        .into_iter()
        .filter(|v| should_include_resource(v, &options.include))
        .collect();

    let remote_lookup = if options.resolve_modrinth_online
        && let Some(client) = modrinth_client
    {
        resolve_remote_versions(client, &selected_views, cancel.clone()).await?
    } else {
        HashMap::new()
    };

    let mut remote_files = Vec::new();
    let mut override_entries: Vec<(String, PathBuf)> = Vec::new();

    for view in &selected_views {
        let abs_path = inst.instance_dir.join(&view.reference.relative_path);
        if !abs_path.is_file() {
            continue;
        }
        if let Some(blob) = &view.blob {
            let key = blob.hashes.sha512.to_ascii_lowercase();
            if let Some(ver) = remote_lookup.get(&key)
                && let Some(file) = ver.files.iter().find(|f| {
                    f.hashes.sha512.eq_ignore_ascii_case(&key)
                        && (f.url.starts_with("https://") || f.url.starts_with("http://"))
                })
            {
                let _ = resources.index().update_modrinth_cache(
                    &blob.hashes.sha256,
                    Some(&ver.project_id),
                    Some(&ver.id),
                );
                remote_files.push(MrpackFile {
                    path: view.reference.relative_path.clone(),
                    hashes: MrpackHashes {
                        sha1: blob.hashes.sha1.clone(),
                        sha512: blob.hashes.sha512.clone(),
                    },
                    env: Some(MrpackFileEnv::default()),
                    downloads: vec![file.url.clone()],
                    file_size: if file.size > 0 {
                        file.size
                    } else {
                        blob.hashes.size
                    },
                });
                continue;
            }
        }
        override_entries.push((view.reference.relative_path.clone(), abs_path));
    }

    collect_exclusive_overrides(&inst.instance_dir, &options.include, &mut override_entries)?;

    let dependencies = build_dependencies(&inst.manifest.mc_version, &inst.manifest.loader)?;
    let pack_name = options
        .pack_name
        .clone()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| inst.manifest.name.clone());
    let index = MrpackIndex {
        format_version: 1,
        game: "minecraft".to_owned(),
        version_id: options.pack_version.clone(),
        name: pack_name,
        summary: options.summary.clone(),
        files: remote_files,
        dependencies,
    };

    let total_override_bytes = write_mrpack_atomically(output_path, &index, &override_entries)?;
    let archive_size_bytes = fs::metadata(output_path).map(|m| m.len()).unwrap_or(0);

    Ok(MrpackExportReport {
        output_path: output_path.to_path_buf(),
        remote_file_count: index.files.len(),
        override_file_count: override_entries.len(),
        total_override_bytes,
        archive_size_bytes,
    })
}

fn should_include_resource(view: &InstanceResourceView, include: &ExportIncludeOptions) -> bool {
    if !view.reference.enabled && !include.include_disabled {
        return false;
    }
    match view.reference.kind {
        ResourceKind::Mod => include.mods,
        ResourceKind::ResourcePack => include.resourcepacks,
        ResourceKind::ShaderPack => include.shaderpacks,
        ResourceKind::DataPack => include.saves,
        ResourceKind::Unknown => false,
    }
}

async fn resolve_remote_versions(
    client: &ModrinthClient,
    views: &[InstanceResourceView],
    cancel: CancellationToken,
) -> Result<HashMap<String, ProjectVersion>> {
    let hashes: Vec<String> = views
        .iter()
        .filter_map(|v| v.blob.as_ref())
        .map(|b| b.hashes.sha512.clone())
        .filter(|h| !h.is_empty())
        .collect();
    if hashes.is_empty() {
        return Ok(HashMap::new());
    }
    client
        .get_versions_by_hashes(&hashes, HashAlgorithmKind::Sha512, cancel)
        .await
}

fn build_dependencies(
    mc_version: &str,
    loader: &silex_core::instance::LoaderSpec,
) -> Result<BTreeMap<String, String>> {
    let mut deps = BTreeMap::new();
    deps.insert("minecraft".to_owned(), mc_version.to_owned());
    match loader.kind {
        LoaderKind::Vanilla => {}
        LoaderKind::Fabric => {
            if let Some(ver) = loader.version.as_deref().filter(|v| !v.is_empty()) {
                deps.insert("fabric-loader".to_owned(), ver.to_owned());
            }
        }
        LoaderKind::NeoForge => {
            if let Some(ver) = loader.version.as_deref().filter(|v| !v.is_empty()) {
                deps.insert("neoforge".to_owned(), ver.to_owned());
            }
        }
        LoaderKind::Forge => {
            if let Some(ver) = loader.version.as_deref().filter(|v| !v.is_empty()) {
                deps.insert("forge".to_owned(), ver.to_owned());
            }
        }
        LoaderKind::OptiFine => {
            return Err(ContentError::Modpack {
                detail: "standalone OptiFine loader cannot be exported in standard mrpack"
                    .to_owned(),
            });
        }
    }
    Ok(deps)
}

fn collect_exclusive_overrides(
    instance_dir: &Path,
    include: &ExportIncludeOptions,
    out: &mut Vec<(String, PathBuf)>,
) -> Result<()> {
    if include.config {
        let cfg_dir = instance_dir.join("config");
        if cfg_dir.is_dir() {
            collect_dir_recursive(&cfg_dir, instance_dir, out)?;
        }
    }
    if include.options_txt {
        let opts_file = instance_dir.join("options.txt");
        if opts_file.is_file() {
            out.push(("options.txt".to_owned(), opts_file));
        }
    }
    if include.saves {
        let saves_dir = instance_dir.join("saves");
        if saves_dir.is_dir() {
            collect_dir_recursive(&saves_dir, instance_dir, out)?;
        }
    }
    for extra in &include.extra_paths {
        let safe_rel = validate_mrpack_entry_path(extra)?;
        let abs = instance_dir.join(&safe_rel);
        if abs.is_dir() {
            collect_dir_recursive(&abs, instance_dir, out)?;
        } else if abs.is_file() {
            out.push((safe_rel, abs));
        }
    }
    Ok(())
}

fn collect_dir_recursive(
    dir: &Path,
    instance_root: &Path,
    out: &mut Vec<(String, PathBuf)>,
) -> Result<()> {
    for entry in fs::read_dir(dir).map_err(|source| ContentError::Io {
        path: dir.to_path_buf(),
        source,
    })? {
        let entry = entry.map_err(|source| ContentError::Io {
            path: dir.to_path_buf(),
            source,
        })?;
        let file_type = entry.file_type().map_err(|source| ContentError::Io {
            path: entry.path(),
            source,
        })?;
        if file_type.is_symlink() {
            continue;
        }
        let path = entry.path();
        let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
            continue;
        };
        if file_type.is_dir() {
            if EXCLUDED_DIRS.contains(&name.to_ascii_lowercase().as_str()) {
                continue;
            }
            collect_dir_recursive(&path, instance_root, out)?;
        } else if file_type.is_file() {
            if name == INSTANCE_MANIFEST_FILE_NAME
                || name.starts_with(".silex-")
                || name.ends_with(".tmp")
                || name.ends_with(".part")
            {
                continue;
            }
            let rel = path
                .strip_prefix(instance_root)
                .map_err(|_| ContentError::Modpack {
                    detail: format!("override file escapes instance root: {}", path.display()),
                })?
                .to_string_lossy()
                .replace('\\', "/");
            out.push((rel, path));
        }
    }
    Ok(())
}

fn write_mrpack_atomically(
    output_path: &Path,
    index: &MrpackIndex,
    overrides: &[(String, PathBuf)],
) -> Result<u64> {
    let parent = output_path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(parent).map_err(|source| ContentError::Io {
        path: parent.to_path_buf(),
        source,
    })?;
    let temp_path = parent.join(format!(".silex-export-{}.tmp", Uuid::new_v4()));

    let result = (|| -> Result<u64> {
        let file = File::create(&temp_path).map_err(|source| ContentError::Io {
            path: temp_path.clone(),
            source,
        })?;
        let mut zip = ZipWriter::new(file);
        let zip_opts =
            SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);

        let index_bytes =
            serde_json::to_vec_pretty(index).map_err(|err| ContentError::Modpack {
                detail: format!("failed to serialize {MRPACK_INDEX_FILE_NAME}: {err}"),
            })?;
        zip.start_file(MRPACK_INDEX_FILE_NAME, zip_opts)
            .map_err(|err| ContentError::Modpack {
                detail: format!("zip write error: {err}"),
            })?;
        zip.write_all(&index_bytes)
            .map_err(|source| ContentError::Io {
                path: temp_path.clone(),
                source,
            })?;

        let mut total_bytes = 0u64;
        let mut seen = std::collections::HashSet::new();
        for (rel, abs) in overrides {
            if !seen.insert(rel.as_str()) {
                continue;
            }
            let entry_name = format!("overrides/{rel}");
            zip.start_file(&entry_name, zip_opts)
                .map_err(|err| ContentError::Modpack {
                    detail: format!("zip write error for '{entry_name}': {err}"),
                })?;
            let mut src = File::open(abs).map_err(|source| ContentError::Io {
                path: abs.clone(),
                source,
            })?;
            let copied = io::copy(&mut src, &mut zip).map_err(|source| ContentError::Io {
                path: temp_path.clone(),
                source,
            })?;
            total_bytes = total_bytes.saturating_add(copied);
        }

        let mut finished = zip.finish().map_err(|err| ContentError::Modpack {
            detail: format!("failed to finalize mrpack zip: {err}"),
        })?;
        finished.flush().map_err(|source| ContentError::Io {
            path: temp_path.clone(),
            source,
        })?;
        finished.sync_all().map_err(|source| ContentError::Io {
            path: temp_path.clone(),
            source,
        })?;
        drop(finished);

        fs::rename(&temp_path, output_path).map_err(|source| ContentError::Io {
            path: output_path.to_path_buf(),
            source,
        })?;
        Ok(total_bytes)
    })();

    if result.is_err() {
        let _ = remove_file_forcing_writable(&temp_path);
    }
    result
}

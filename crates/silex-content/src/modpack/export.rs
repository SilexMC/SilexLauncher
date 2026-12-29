//! 标准 `.mrpack` 整合包瘦身导出引擎（命中 Modrinth 自动写远程下载条目）。

use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::path::{Path, PathBuf};

use silex_core::CoreError;
use silex_core::instance::LoaderKind;
use tokio_util::sync::CancellationToken;

use crate::error::{ContentError, Result};
use crate::modpack::model::{
    ExportIncludeOptions, MrpackExportOptions, MrpackExportReport, MrpackFile, MrpackFileEnv,
    MrpackHashes, MrpackIndex,
};
use crate::modpack::pack_writer::{collect_exclusive_overrides, write_mrpack_atomically};
use crate::modrinth::{HashAlgorithmKind, ModrinthClient, ProjectVersion};
use crate::store::{InstanceResourceView, ResourceKind, ResourceManager};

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

//! OptiFine 内嵌 LaunchWrapper 提取、依赖准备与继承版 `version.json` 构造辅助。

use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};

use tokio_util::sync::CancellationToken;
use zip::ZipArchive;

use crate::error::{CoreError, Result};
use crate::instance::{InstanceRecord, LoaderKind};
use crate::loader::common::{bind_instance_loader, emit_event, write_version_metadata_atomic};
use crate::loader::processor::{
    MAX_ARCHIVE_TEXT_BYTES, copy_zip_entry_to_file, join_safe_relative_path,
};
use crate::loader::validate_safe_id;
use crate::minecraft::manifest::VersionType;
use crate::minecraft::version::{ArgumentEntry, Library, VersionArguments, VersionMetadata};
use crate::net::{DownloadTask, Downloader, ProgressCallback, ResourceKind};

use super::types::{
    LAUNCHWRAPPER_LEGACY_COORD, LAUNCHWRAPPER_LEGACY_REL_PATH, LAUNCHWRAPPER_LEGACY_VERSION,
    OptiFineInstallEvent, OptiFineInstallOptions, OptiFineProgressCallback,
};

/// 从 OptiFine 安装器 ZIP 中单次读取 `launchwrapper-of.txt` 并提取对应 JAR 至 `libraries_dir`。
///
/// 若安装包不存在该标记文件或版本为空/等于 `1.12`，返回 `Ok(None)` 提示回退下载经典版。
pub(super) fn extract_embedded_launchwrapper(
    installer_jar: &Path,
    libraries_dir: &Path,
) -> Result<Option<String>> {
    let file = File::open(installer_jar).map_err(|source| CoreError::io(installer_jar, source))?;
    let mut archive = ZipArchive::new(file).map_err(|err| CoreError::InvalidMetadata {
        detail: format!("failed to open optifine installer jar: {err}"),
    })?;

    let raw_version = match archive.by_name("launchwrapper-of.txt") {
        Ok(entry) => {
            if entry.size() > MAX_ARCHIVE_TEXT_BYTES {
                return Err(CoreError::InvalidMetadata {
                    detail: "launchwrapper-of.txt exceeds text size limit".to_owned(),
                });
            }
            let mut buf = String::new();
            entry
                .take(MAX_ARCHIVE_TEXT_BYTES + 1)
                .read_to_string(&mut buf)
                .map_err(|err| CoreError::InvalidMetadata {
                    detail: format!("failed to read launchwrapper-of.txt: {err}"),
                })?;
            if buf.len() as u64 > MAX_ARCHIVE_TEXT_BYTES {
                return Err(CoreError::InvalidMetadata {
                    detail: "launchwrapper-of.txt exceeded max decoded size".to_owned(),
                });
            }
            buf
        }
        Err(zip::result::ZipError::FileNotFound) => return Ok(None),
        Err(err) => {
            return Err(CoreError::InvalidMetadata {
                detail: format!("failed to inspect launchwrapper-of.txt: {err}"),
            });
        }
    };

    let version = raw_version.trim();
    if version.is_empty() || version == LAUNCHWRAPPER_LEGACY_VERSION {
        return Ok(None);
    }
    validate_safe_id("launchwrapper-of version", version)?;

    let entry_name = format!("launchwrapper-of-{version}.jar");
    let mut entry = archive
        .by_name(&entry_name)
        .map_err(|err| CoreError::InvalidMetadata {
            detail: format!("embedded '{entry_name}' not found in optifine installer: {err}"),
        })?;
    let rel_path = format!("optifine/launchwrapper-of/{version}/launchwrapper-of-{version}.jar");
    let target = join_safe_relative_path(libraries_dir, &rel_path)?;
    copy_zip_entry_to_file(&mut entry, &target)?;

    Ok(Some(format!("optifine:launchwrapper-of:{version}")))
}

/// LaunchWrapper 准备请求参数。
pub(super) struct LaunchWrapperRequest<'a> {
    pub installer_jar: &'a Path,
    pub libraries_dir: &'a Path,
    pub libraries_base_url: &'a str,
    pub cancel: &'a CancellationToken,
    pub dl_cb: Option<ProgressCallback>,
    pub progress: Option<&'a OptiFineProgressCallback>,
}

/// 准备 LaunchWrapper 依赖（优先在阻塞线程池中提取内嵌 JAR，缺失时回退下载经典版 1.12）。
pub(super) async fn prepare_launchwrapper(
    downloader: &Downloader,
    req: LaunchWrapperRequest<'_>,
) -> Result<String> {
    let LaunchWrapperRequest {
        installer_jar,
        libraries_dir,
        libraries_base_url,
        cancel,
        dl_cb,
        progress,
    } = req;
    let jar_owned = installer_jar.to_path_buf();
    let libs_owned = libraries_dir.to_path_buf();
    let embedded = tokio::task::spawn_blocking(move || {
        extract_embedded_launchwrapper(&jar_owned, &libs_owned)
    })
    .await
    .map_err(|err| CoreError::join_io(installer_jar, &err))??;
    if let Some(coord) = embedded {
        emit_event(
            progress,
            OptiFineInstallEvent::PreparingLaunchWrapper {
                coord: coord.clone(),
            },
        );
        return Ok(coord);
    }

    let coord = LAUNCHWRAPPER_LEGACY_COORD.to_owned();
    emit_event(
        progress,
        OptiFineInstallEvent::PreparingLaunchWrapper {
            coord: coord.clone(),
        },
    );
    let target = join_safe_relative_path(libraries_dir, LAUNCHWRAPPER_LEGACY_REL_PATH)?;
    let exists = tokio::fs::metadata(&target)
        .await
        .map(|meta| meta.is_file())
        .unwrap_or(false);
    if !exists {
        let base = libraries_base_url.trim_end_matches('/');
        let url = format!("{base}/{LAUNCHWRAPPER_LEGACY_REL_PATH}");
        let task = DownloadTask::new(ResourceKind::Library, url, &target);
        downloader
            .download_file(&task, cancel.clone(), dl_cb)
            .await?;
    }
    Ok(coord)
}

/// 独立 OptiFine 元数据写入请求参数。
pub(super) struct StandaloneMetadataRequest<'a> {
    pub mc_version: &'a str,
    pub version_label: &'a str,
    pub options: &'a OptiFineInstallOptions,
    pub version_id: &'a str,
    pub optifine_lib_coord: &'a str,
    pub launchwrapper_coord: &'a str,
    pub progress: Option<&'a OptiFineProgressCallback>,
}

/// 异步原子写入 OptiFine 独立版 `version.json` 并可选绑定至目标独立实例。
pub(super) async fn finalize_standalone_metadata(
    req: StandaloneMetadataRequest<'_>,
) -> Result<(PathBuf, Option<InstanceRecord>)> {
    let StandaloneMetadataRequest {
        mc_version,
        version_label,
        options,
        version_id,
        optifine_lib_coord,
        launchwrapper_coord,
        progress,
    } = req;
    emit_event(
        progress,
        OptiFineInstallEvent::WritingVersionMetadata {
            version_id: version_id.to_owned(),
        },
    );
    let version_meta = build_standalone_metadata(
        version_id,
        mc_version,
        optifine_lib_coord,
        launchwrapper_coord,
    );
    let version_json_path =
        write_version_metadata_atomic(&options.shared_dir, version_id, &version_meta, "optifine")
            .await?;
    let instance = bind_instance_loader(
        options.bind_instance.as_ref(),
        LoaderKind::OptiFine,
        version_label,
        version_id,
    )
    .await?;
    Ok((version_json_path, instance))
}

/// 构造 OptiFine 独立运行的继承版 [`VersionMetadata`]。
///
/// 统一通过 `arguments.game` 注入 `--tweakClass optifine.OptiFineTweaker`，
/// 确保在 1.12.2 老版与 1.13+ 新版继承链拍平后均生效。
pub(super) fn build_standalone_metadata(
    version_id: &str,
    mc_version: &str,
    optifine_lib_coord: &str,
    launchwrapper_coord: &str,
) -> VersionMetadata {
    VersionMetadata {
        id: version_id.to_owned(),
        inherits_from: Some(mc_version.to_owned()),
        jar: None,
        version_type: Some(VersionType::Release),
        main_class: "net.minecraft.launchwrapper.Launch".to_owned(),
        minecraft_arguments: None,
        arguments: Some(VersionArguments {
            game: vec![
                ArgumentEntry::Simple("--tweakClass".to_owned()),
                ArgumentEntry::Simple("optifine.OptiFineTweaker".to_owned()),
            ],
            jvm: Vec::new(),
        }),
        asset_index: None,
        assets: None,
        downloads: None,
        java_version: None,
        libraries: vec![
            Library {
                name: optifine_lib_coord.to_owned(),
                downloads: None,
                url: None,
                natives: Default::default(),
                extract: None,
                rules: Vec::new(),
            },
            Library {
                name: launchwrapper_coord.to_owned(),
                downloads: None,
                url: None,
                natives: Default::default(),
                extract: None,
                rules: Vec::new(),
            },
        ],
        compliance_level: None,
        time: None,
        release_time: None,
    }
}

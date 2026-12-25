//! OptiFine 内嵌 LaunchWrapper 提取与继承版 `version.json` 构造辅助。

use std::fs::File;
use std::io::Read;
use std::path::Path;

use zip::ZipArchive;

use crate::error::{CoreError, Result};
use crate::game::loader::processor::{
    MAX_ARCHIVE_TEXT_BYTES, copy_zip_entry_to_file, join_safe_relative_path,
};
use crate::game::loader::{io_err, validate_safe_id};
use crate::minecraft::manifest::VersionType;
use crate::minecraft::version::{ArgumentEntry, Library, VersionArguments, VersionMetadata};

use super::types::LAUNCHWRAPPER_LEGACY_VERSION;

/// 从 OptiFine 安装器 ZIP 中单次读取 `launchwrapper-of.txt` 并提取对应 JAR 至 `libraries_dir`。
///
/// 若安装包不存在该标记文件或版本为空/等于 `1.12`，返回 `Ok(None)` 提示回退下载经典版。
pub(super) fn extract_embedded_launchwrapper(
    installer_jar: &Path,
    libraries_dir: &Path,
) -> Result<Option<String>> {
    let file = File::open(installer_jar).map_err(|source| io_err(installer_jar, source))?;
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

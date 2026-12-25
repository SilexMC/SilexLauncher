//! 经典老版 Forge（1.12.2 及以下）安装器解包与 `versionInfo` 解析逻辑。

use std::fs::File;
use std::path::{Path, PathBuf};

use serde_json::Value;
use zip::ZipArchive;

use crate::error::{CoreError, Result};
use crate::game::loader::processor::{copy_zip_entry_to_file, join_safe_relative_path};
use crate::game::minecraft::VersionMetadata;
use crate::game::minecraft::maven::MavenCoordinate;

/// 经典老版 Forge `http://` 旧仓库地址前缀（规范化为 HTTPS 以便安全下载与镜像重写）。
const LEGACY_HTTP_MAVEN_REWRITES: &[(&str, &str)] = &[
    (
        "http://files.minecraftforge.net/maven",
        "https://files.minecraftforge.net/maven",
    ),
    (
        "http://maven.minecraftforge.net",
        "https://maven.minecraftforge.net",
    ),
];

/// 解包经典老版 Forge（包含 `install` 与 `versionInfo` 节点），返回版本元数据与已提取的 universal JAR 路径。
pub(super) fn unpack_legacy_installer(
    archive: &mut ZipArchive<File>,
    profile_value: &Value,
    libraries_dir: &Path,
) -> Result<(VersionMetadata, PathBuf)> {
    let install_obj = profile_value
        .get("install")
        .and_then(Value::as_object)
        .ok_or_else(|| CoreError::InvalidMetadata {
            detail: "legacy forge install_profile.json is missing object 'install'".to_owned(),
        })?;

    let file_path = install_obj
        .get("filePath")
        .and_then(Value::as_str)
        .filter(|s| !s.trim().is_empty())
        .ok_or_else(|| CoreError::InvalidMetadata {
            detail: "legacy forge install_profile.json is missing 'install.filePath'".to_owned(),
        })?;
    let maven_coord_raw = install_obj
        .get("path")
        .and_then(Value::as_str)
        .filter(|s| !s.trim().is_empty())
        .ok_or_else(|| CoreError::InvalidMetadata {
            detail: "legacy forge install_profile.json is missing 'install.path'".to_owned(),
        })?;

    // 严格校验压缩包内路径与 Maven 坐标，防止 Zip Slip。
    let normalized_entry = file_path.strip_prefix('/').unwrap_or(file_path);
    let _ = join_safe_relative_path(Path::new("zip_root"), normalized_entry)?;

    let coord = MavenCoordinate::parse(maven_coord_raw)?;
    let target_jar = join_safe_relative_path(libraries_dir, &coord.relative_path())?;

    let mut entry =
        archive
            .by_name(normalized_entry)
            .map_err(|err| CoreError::InvalidMetadata {
                detail: format!("legacy forge universal jar '{normalized_entry}' not found: {err}"),
            })?;
    copy_zip_entry_to_file(&mut entry, &target_jar)?;

    let mut version_info = match profile_value.get("versionInfo") {
        Some(Value::Object(_)) => {
            profile_value
                .get("versionInfo")
                .cloned()
                .ok_or_else(|| CoreError::InvalidMetadata {
                    detail: "legacy forge versionInfo missing".to_owned(),
                })?
        }
        Some(Value::String(raw_json)) => {
            serde_json::from_str(raw_json).map_err(|err| CoreError::InvalidMetadata {
                detail: format!("failed to parse legacy forge versionInfo string: {err}"),
            })?
        }
        _ => {
            return Err(CoreError::InvalidMetadata {
                detail: "legacy forge install_profile.json is missing 'versionInfo'".to_owned(),
            });
        }
    };

    normalize_legacy_libraries(&mut version_info);
    let version_meta: VersionMetadata =
        serde_json::from_value(version_info).map_err(|err| CoreError::InvalidMetadata {
            detail: format!("failed to deserialize legacy forge versionInfo: {err}"),
        })?;

    Ok((version_meta, target_jar))
}

/// 过滤明确标记 `clientreq: false` 的服务端专用库，并将旧版 HTTP Maven 地址升级为 HTTPS。
fn normalize_legacy_libraries(version_info: &mut Value) {
    let Some(libs) = version_info
        .get_mut("libraries")
        .and_then(Value::as_array_mut)
    else {
        return;
    };

    libs.retain(|lib| !matches!(lib.get("clientreq").and_then(Value::as_bool), Some(false)));

    for lib in libs.iter_mut() {
        let updated_url = lib.get("url").and_then(Value::as_str).and_then(|url_val| {
            LEGACY_HTTP_MAVEN_REWRITES
                .iter()
                .find_map(|(http_prefix, https_prefix)| {
                    url_val
                        .strip_prefix(http_prefix)
                        .map(|rest| format!("{https_prefix}{rest}"))
                })
        });
        if let (Some(new_url), Some(slot)) = (updated_url, lib.get_mut("url")) {
            *slot = Value::String(new_url);
        }
    }
}

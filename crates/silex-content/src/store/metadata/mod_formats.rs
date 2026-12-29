//! 模组描述文件解析（Fabric / NeoForge / 现代 Forge TOML / 旧版 `mcmod.info`）。

use std::io::{Read, Seek};

use serde_json::Value as JsonValue;
use zip::ZipArchive;

use crate::store::metadata::lenient_json::{json_non_empty_str, parse_lenient_json, strip_bom};
use crate::store::metadata::read_entry_text;
use crate::store::model::{ResourceKind, ResourceMetadata};

/// 解析 `fabric.mod.json`。
pub(super) fn parse_fabric_mod_json(raw: &str, fallback_name: &str) -> Option<ResourceMetadata> {
    let value = parse_lenient_json(raw)?;
    let obj = value.as_object()?;

    let id = json_non_empty_str(obj.get("id"));
    let name = json_non_empty_str(obj.get("name"))
        .or_else(|| id.clone())
        .unwrap_or_else(|| fallback_name.to_owned());
    let version = json_non_empty_str(obj.get("version"));
    let description = json_non_empty_str(obj.get("description"));
    let authors = extract_fabric_authors(obj.get("authors"));
    let icon_path = extract_fabric_icon(obj.get("icon"));

    Some(ResourceMetadata {
        kind: ResourceKind::Mod,
        id,
        name,
        version,
        description,
        authors,
        loader: Some("fabric".to_owned()),
        icon_path,
        pack_format: None,
    })
}

/// 解析 `META-INF/neoforge.mods.toml` 与 `META-INF/mods.toml`。
pub(super) fn parse_mods_toml<R: Read + Seek>(
    raw: &str,
    loader: &str,
    fallback_name: &str,
    archive: &mut ZipArchive<R>,
) -> Option<ResourceMetadata> {
    let value: toml::Value = toml::from_str(strip_bom(raw)).ok()?;
    let mods = value.get("mods")?.as_array()?;
    let first = mods.first()?.as_table()?;

    let id = toml_non_empty_str(first.get("modId"));
    let name = toml_non_empty_str(first.get("displayName"))
        .or_else(|| id.clone())
        .unwrap_or_else(|| fallback_name.to_owned());
    let raw_version = toml_non_empty_str(first.get("version"));
    let version = match raw_version {
        Some(ver) if ver.starts_with("${") => read_manifest_impl_version(archive).or(Some(ver)),
        other => other,
    };
    let description = toml_non_empty_str(first.get("description"));
    let authors = extract_toml_authors(first.get("authors"));
    let icon_path = toml_non_empty_str(first.get("logoFile"));

    Some(ResourceMetadata {
        kind: ResourceKind::Mod,
        id,
        name,
        version,
        description,
        authors,
        loader: Some(loader.to_owned()),
        icon_path,
        pack_format: None,
    })
}

/// 解析经典旧版 Forge 的 `mcmod.info`（兼容数组顶层与 `modList` 对象顶层两种结构）。
pub(super) fn parse_mcmod_info(raw: &str, fallback_name: &str) -> Option<ResourceMetadata> {
    let value = parse_lenient_json(raw)?;
    let entry = match &value {
        JsonValue::Array(items) => items.first()?.as_object()?,
        JsonValue::Object(map) => map.get("modList")?.as_array()?.first()?.as_object()?,
        _ => return None,
    };

    let id = json_non_empty_str(entry.get("modid"));
    let name = json_non_empty_str(entry.get("name"))
        .or_else(|| id.clone())
        .unwrap_or_else(|| fallback_name.to_owned());
    let version = json_non_empty_str(entry.get("version"));
    let description = json_non_empty_str(entry.get("description"));
    let authors = extract_string_array(entry.get("authorList"))
        .or_else(|| extract_string_array(entry.get("authors")))
        .unwrap_or_default();
    let icon_path = json_non_empty_str(entry.get("logoFile"));

    Some(ResourceMetadata {
        kind: ResourceKind::Mod,
        id,
        name,
        version,
        description,
        authors,
        loader: Some("forge".to_owned()),
        icon_path,
        pack_format: None,
    })
}

/// 从 `META-INF/MANIFEST.MF` 提取 `Implementation-Version` 作为 `${file.jarVersion}` 占位符兜底。
fn read_manifest_impl_version<R: Read + Seek>(archive: &mut ZipArchive<R>) -> Option<String> {
    let manifest = read_entry_text(archive, "META-INF/MANIFEST.MF")?;
    for line in manifest.lines() {
        if let Some(rest) = line.strip_prefix("Implementation-Version:") {
            let trimmed = rest.trim();
            if !trimmed.is_empty() {
                return Some(trimmed.to_owned());
            }
        }
    }
    None
}

/// 提取 `fabric.mod.json` 的 `authors`（兼容纯字符串与 `{ "name": ... }` 对象两种写法）。
fn extract_fabric_authors(value: Option<&JsonValue>) -> Vec<String> {
    let Some(items) = value.and_then(JsonValue::as_array) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for item in items {
        if let Some(name) = item.as_str().map(str::trim).filter(|s| !s.is_empty()) {
            out.push(name.to_owned());
        } else if let Some(name) = item
            .as_object()
            .and_then(|obj| json_non_empty_str(obj.get("name")))
        {
            out.push(name);
        }
    }
    out
}

/// 提取 `fabric.mod.json` 的 `icon`（兼容单路径字符串与尺寸映射表）。
fn extract_fabric_icon(value: Option<&JsonValue>) -> Option<String> {
    match value? {
        JsonValue::String(path) => {
            let trimmed = path.trim();
            (!trimmed.is_empty()).then(|| trimmed.to_owned())
        }
        JsonValue::Object(map) => map
            .values()
            .filter_map(JsonValue::as_str)
            .map(str::trim)
            .find(|s| !s.is_empty())
            .map(str::to_owned),
        _ => None,
    }
}

/// 提取 TOML 的 `authors`（兼容逗号分隔字符串与字符串数组）。
fn extract_toml_authors(value: Option<&toml::Value>) -> Vec<String> {
    match value {
        Some(toml::Value::String(s)) => s
            .split(',')
            .map(str::trim)
            .filter(|part| !part.is_empty())
            .map(str::to_owned)
            .collect(),
        Some(toml::Value::Array(items)) => items
            .iter()
            .filter_map(toml::Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .collect(),
        _ => Vec::new(),
    }
}

/// 提取 JSON 字符串数组。
fn extract_string_array(value: Option<&JsonValue>) -> Option<Vec<String>> {
    let items = value?.as_array()?;
    let out: Vec<String> = items
        .iter()
        .filter_map(JsonValue::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .collect();
    Some(out)
}

/// 读取非空 TOML 字符串并裁剪首尾空白。
fn toml_non_empty_str(value: Option<&toml::Value>) -> Option<String> {
    let text = value?.as_str()?.trim();
    (!text.is_empty()).then(|| text.to_owned())
}

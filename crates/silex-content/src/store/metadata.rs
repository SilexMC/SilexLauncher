//! 本地模组、资源包、数据包与光影包归档元数据解析器。
//!
//! 按优先级识别 6 类常见格式：
//! 1. `fabric.mod.json`（Fabric 模组）
//! 2. `META-INF/neoforge.mods.toml`（NeoForge 模组）
//! 3. `META-INF/mods.toml`（现代 Forge 模组）
//! 4. `mcmod.info`（经典旧版 Forge 模组）
//! 5. `pack.mcmeta`（资源包 / 数据包）
//! 6. `shaders/` 特征（Iris / OptiFine 光影包）
//!
//! 任何畸形归档、缺字段或损坏 JSON/TOML 均安全降级回退文件名，严禁 panic。

use std::fs::File;
use std::io::{Cursor, Read, Seek};
use std::path::Path;

use serde_json::Value as JsonValue;
use zip::ZipArchive;

use crate::store::link::DISABLED_SUFFIX;
use crate::store::model::{ResourceKind, ResourceMetadata};

/// 单个元数据描述文件最大读取字节数（2 MiB），防止恶意或异常归档耗尽内存。
const MAX_METADATA_ENTRY_BYTES: u64 = 2 * 1024 * 1024;

/// 从文件名推导出人类可读的回退展示名（自动剥离 `.disabled` 及 `.jar`/`.zip` 后缀）。
pub fn fallback_display_name(file_name: &str) -> String {
    let trimmed = file_name.trim();
    let without_disabled = trimmed.strip_suffix(DISABLED_SUFFIX).unwrap_or(trimmed);
    let stem = without_disabled
        .strip_suffix(".jar")
        .or_else(|| without_disabled.strip_suffix(".zip"))
        .or_else(|| without_disabled.strip_suffix(".litemod"))
        .unwrap_or(without_disabled);
    if stem.is_empty() {
        trimmed.to_owned()
    } else {
        stem.to_owned()
    }
}

/// 从本地文件路径解析资源元数据；文件无法打开或损坏时安全回退为文件名元数据。
pub fn parse_metadata_from_path(path: &Path) -> ResourceMetadata {
    let file_name = path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("unknown");
    parse_metadata_from_path_with_name(path, file_name)
}

/// 从本地文件路径解析资源元数据，并显式指定用于回退展示的文件名（适用于 CAS blob 路径）。
pub fn parse_metadata_from_path_with_name(path: &Path, file_name: &str) -> ResourceMetadata {
    let Ok(file) = File::open(path) else {
        return ResourceMetadata::fallback(ResourceKind::Unknown, fallback_display_name(file_name));
    };
    parse_metadata_from_reader(file, file_name)
}

/// 从内存字节切片解析资源元数据。
pub fn parse_metadata_from_bytes(bytes: &[u8], file_name: &str) -> ResourceMetadata {
    parse_metadata_from_reader(Cursor::new(bytes), file_name)
}

/// 从支持随机读取的归档流解析资源元数据。
pub fn parse_metadata_from_reader<R: Read + Seek>(reader: R, file_name: &str) -> ResourceMetadata {
    let fallback_name = fallback_display_name(file_name);
    let Ok(mut archive) = ZipArchive::new(reader) else {
        return ResourceMetadata::fallback(ResourceKind::Unknown, fallback_name);
    };

    if let Some(text) = read_entry_text(&mut archive, "fabric.mod.json")
        && let Some(meta) = parse_fabric_mod_json(&text, &fallback_name)
    {
        return meta;
    }

    if let Some(text) = read_entry_text(&mut archive, "META-INF/neoforge.mods.toml")
        && let Some(meta) = parse_mods_toml(&text, "neoforge", &fallback_name, &mut archive)
    {
        return meta;
    }

    if let Some(text) = read_entry_text(&mut archive, "META-INF/mods.toml")
        && let Some(meta) = parse_mods_toml(&text, "forge", &fallback_name, &mut archive)
    {
        return meta;
    }

    if let Some(text) = read_entry_text(&mut archive, "mcmod.info")
        && let Some(meta) = parse_mcmod_info(&text, &fallback_name)
    {
        return meta;
    }

    if let Some(text) = read_entry_text(&mut archive, "pack.mcmeta")
        && let Some(meta) = parse_pack_mcmeta(&text, &fallback_name, &archive)
    {
        return meta;
    }

    if detect_shader_pack(&archive) {
        return ResourceMetadata::fallback(ResourceKind::ShaderPack, fallback_name);
    }

    ResourceMetadata::fallback(ResourceKind::Unknown, fallback_name)
}

/// 解析 `fabric.mod.json`。
fn parse_fabric_mod_json(raw: &str, fallback_name: &str) -> Option<ResourceMetadata> {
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
fn parse_mods_toml<R: Read + Seek>(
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
fn parse_mcmod_info(raw: &str, fallback_name: &str) -> Option<ResourceMetadata> {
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

/// 解析 `pack.mcmeta`，并结合归档内部目录结构区分资源包（`assets/`）与数据包（`data/`）。
fn parse_pack_mcmeta<R: Read + Seek>(
    raw: &str,
    fallback_name: &str,
    archive: &ZipArchive<R>,
) -> Option<ResourceMetadata> {
    let value = parse_lenient_json(raw)?;
    let pack = value.get("pack")?.as_object()?;

    let pack_format = pack.get("pack_format").and_then(JsonValue::as_i64);
    let description = pack.get("description").and_then(extract_mc_text_component);

    let mut has_assets = false;
    let mut has_data = false;
    let mut has_pack_icon = false;
    for name in archive.file_names().flatten() {
        let normalized = name.trim_start_matches("./");
        if normalized.starts_with("assets/") {
            has_assets = true;
        } else if normalized.starts_with("data/") {
            has_data = true;
        } else if normalized == "pack.png" {
            has_pack_icon = true;
        }
    }

    let kind = if has_data && !has_assets {
        ResourceKind::DataPack
    } else {
        ResourceKind::ResourcePack
    };

    Some(ResourceMetadata {
        kind,
        id: None,
        name: fallback_name.to_owned(),
        version: None,
        description,
        authors: Vec::new(),
        loader: None,
        icon_path: has_pack_icon.then(|| "pack.png".to_owned()),
        pack_format,
    })
}

/// 通过归档路径特征识别光影包（支持根目录或单层子目录包裹的 `shaders/` 结构）。
fn detect_shader_pack<R: Read + Seek>(archive: &ZipArchive<R>) -> bool {
    for raw_name in archive.file_names().flatten() {
        let normalized = raw_name.trim_start_matches("./").to_ascii_lowercase();
        let in_shaders_dir = normalized.starts_with("shaders/") || normalized.contains("/shaders/");
        if !in_shaders_dir {
            continue;
        }
        if normalized.ends_with("shaders.properties")
            || normalized.ends_with(".fsh")
            || normalized.ends_with(".vsh")
            || normalized.ends_with(".gsh")
            || normalized.ends_with(".csh")
        {
            return true;
        }
    }
    false
}

/// 在上限保护下读取归档内指定条目的 UTF-8 文本内容。
fn read_entry_text<R: Read + Seek>(archive: &mut ZipArchive<R>, name: &str) -> Option<String> {
    let entry = archive.by_name(name).ok()?;
    let mut limited = entry.take(MAX_METADATA_ENTRY_BYTES);
    let mut buf = Vec::new();
    limited.read_to_end(&mut buf).ok()?;
    Some(String::from_utf8_lossy(&buf).into_owned())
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

/// 提取 `pack.mcmeta` 的 `description`（兼容字符串、文本组件对象与组件数组）。
fn extract_mc_text_component(value: &JsonValue) -> Option<String> {
    match value {
        JsonValue::String(s) => {
            let trimmed = s.trim();
            (!trimmed.is_empty()).then(|| trimmed.to_owned())
        }
        JsonValue::Object(map) => json_non_empty_str(map.get("text")),
        JsonValue::Array(items) => {
            let joined: String = items
                .iter()
                .filter_map(extract_mc_text_component)
                .collect::<Vec<_>>()
                .join("");
            let trimmed = joined.trim();
            (!trimmed.is_empty()).then(|| trimmed.to_owned())
        }
        _ => None,
    }
}

/// 读取非空 JSON 字符串并裁剪首尾空白。
fn json_non_empty_str(value: Option<&JsonValue>) -> Option<String> {
    let text = value?.as_str()?.trim();
    (!text.is_empty()).then(|| text.to_owned())
}

/// 读取非空 TOML 字符串并裁剪首尾空白。
fn toml_non_empty_str(value: Option<&toml::Value>) -> Option<String> {
    let text = value?.as_str()?.trim();
    (!text.is_empty()).then(|| text.to_owned())
}

/// 剥离文本开头可能存在的 UTF-8 BOM。
fn strip_bom(raw: &str) -> &str {
    raw.strip_prefix('\u{feff}').unwrap_or(raw)
}

/// 宽松 JSON 解析器：优先走标准 `serde_json` 快路径，失败时自动修复
/// Minecraft 模组/资源包元数据中常见的未转义字符串控制字符（如裸换行符）、
/// 单行/块注释与尾随逗号后再解析。
fn parse_lenient_json(raw: &str) -> Option<JsonValue> {
    let trimmed = strip_bom(raw);
    if let Ok(value) = serde_json::from_str::<JsonValue>(trimmed) {
        return Some(value);
    }
    let sanitized = strip_trailing_commas(&sanitize_json_strings_and_comments(trimmed));
    serde_json::from_str::<JsonValue>(&sanitized).ok()
}

/// 转义 JSON 字符串字面量内部的裸控制字符，并移除字符串外的 `//` 与 `/* */` 注释。
fn sanitize_json_strings_and_comments(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut chars = raw.chars().peekable();
    let mut in_string = false;
    let mut escape = false;

    while let Some(ch) = chars.next() {
        if in_string {
            if escape {
                out.push(ch);
                escape = false;
            } else if ch == '\\' {
                out.push(ch);
                escape = true;
            } else if ch == '"' {
                out.push(ch);
                in_string = false;
            } else if ch == '\n' {
                out.push_str("\\n");
            } else if ch == '\r' {
                out.push_str("\\r");
            } else if ch == '\t' {
                out.push_str("\\t");
            } else if (ch as u32) < 0x20 {
                let code = ch as u32;
                out.push_str(&format!("\\u{code:04x}"));
            } else {
                out.push(ch);
            }
        } else if ch == '"' {
            out.push(ch);
            in_string = true;
        } else if ch == '/' && chars.peek() == Some(&'/') {
            chars.next();
            for next_ch in chars.by_ref() {
                if next_ch == '\n' {
                    out.push('\n');
                    break;
                }
            }
        } else if ch == '/' && chars.peek() == Some(&'*') {
            chars.next();
            while let Some(next_ch) = chars.next() {
                if next_ch == '*' && chars.peek() == Some(&'/') {
                    chars.next();
                    break;
                }
            }
        } else {
            out.push(ch);
        }
    }

    out
}

/// 移除 JSON 对象与数组末尾的多余尾随逗号（仅处理字符串字面量之外的逗号）。
fn strip_trailing_commas(raw: &str) -> String {
    let bytes = raw.as_bytes();
    let mut out = String::with_capacity(raw.len());
    let mut in_string = false;
    let mut escape = false;

    let mut i = 0;
    while i < bytes.len() {
        let ch = raw[i..].chars().next().unwrap_or('\0');
        let ch_len = ch.len_utf8();
        if in_string {
            out.push(ch);
            if escape {
                escape = false;
            } else if ch == '\\' {
                escape = true;
            } else if ch == '"' {
                in_string = false;
            }
        } else if ch == '"' {
            out.push(ch);
            in_string = true;
        } else if ch == ',' {
            let next_non_ws = raw[i + ch_len..].chars().find(|c| !c.is_whitespace());
            if !matches!(next_non_ws, Some('}' | ']')) {
                out.push(ch);
            }
        } else {
            out.push(ch);
        }
        i += ch_len;
    }

    out
}

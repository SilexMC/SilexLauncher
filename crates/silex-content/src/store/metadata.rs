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

mod lenient_json;
mod mod_formats;
mod pack_formats;

use std::fs::File;
use std::io::{Cursor, Read, Seek};
use std::path::Path;

use zip::ZipArchive;

use crate::store::link::DISABLED_SUFFIX;
use crate::store::model::{ResourceKind, ResourceMetadata};

use mod_formats::{parse_fabric_mod_json, parse_mcmod_info, parse_mods_toml};
use pack_formats::{detect_shader_pack, parse_pack_mcmeta};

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

/// 在上限保护下读取归档内指定条目的 UTF-8 文本内容。
pub(super) fn read_entry_text<R: Read + Seek>(
    archive: &mut ZipArchive<R>,
    name: &str,
) -> Option<String> {
    let entry = archive.by_name(name).ok()?;
    let mut limited = entry.take(MAX_METADATA_ENTRY_BYTES);
    let mut buf = Vec::new();
    limited.read_to_end(&mut buf).ok()?;
    Some(String::from_utf8_lossy(&buf).into_owned())
}

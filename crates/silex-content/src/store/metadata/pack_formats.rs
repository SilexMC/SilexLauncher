//! 资源包/数据包（`pack.mcmeta`）解析与 Iris / OptiFine 光影包识别。

use std::io::{Read, Seek};

use serde_json::Value as JsonValue;
use zip::ZipArchive;

use crate::store::metadata::lenient_json::{extract_mc_text_component, parse_lenient_json};
use crate::store::model::{ResourceKind, ResourceMetadata};

/// 解析 `pack.mcmeta`，并结合归档内部目录结构区分资源包（`assets/`）与数据包（`data/`）。
pub(super) fn parse_pack_mcmeta<R: Read + Seek>(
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
pub(super) fn detect_shader_pack<R: Read + Seek>(archive: &ZipArchive<R>) -> bool {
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

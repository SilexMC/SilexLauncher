//! 跨版本 Minecraft 客户端 `.jar` 条目扫描与资产索引构建。

use std::collections::{BTreeMap, HashSet};
use std::fs::File;

use zip::ZipArchive;

use crate::sys::id::validate_safe_id;

use super::ITEM_ICON_PREFIX;

/// 1.21.2+ 外层盔甲贴图前缀。
const NEW_ARMOR_LAYER1_PREFIX: &str = "assets/minecraft/textures/entity/equipment/humanoid/";
/// 1.21.2+ 内层护腿贴图前缀。
const NEW_ARMOR_LAYER2_PREFIX: &str =
    "assets/minecraft/textures/entity/equipment/humanoid_leggings/";
/// 1.20~1.21.1 旧版盔甲贴图前缀。
const LEGACY_ARMOR_PREFIX: &str = "assets/minecraft/textures/models/armor/";

/// 1.21.2+ 外层纹饰遮罩前缀。
const NEW_TRIM_LAYER1_PREFIX: &str = "assets/minecraft/textures/trims/entity/humanoid/";
/// 1.21.2+ 内层护腿纹饰遮罩前缀。
const NEW_TRIM_LAYER2_PREFIX: &str = "assets/minecraft/textures/trims/entity/humanoid_leggings/";
/// 1.20~1.21.1 旧版纹饰遮罩前缀。
const LEGACY_TRIM_PREFIX: &str = "assets/minecraft/textures/trims/models/armor/";

/// 纹饰调色板目录前缀（1.20~1.21.x 旧路径）。
const TRIM_PALETTE_PREFIX: &str = "assets/minecraft/textures/trims/color_palettes/";
/// 纹饰调色板目录前缀（26.x 新路径）。
const NEW_TRIM_PALETTE_PREFIX: &str = "assets/minecraft/textures/palettes/trim/";
/// 纹饰基础灰度调色板完整路径（26.x 新路径）。
const NEW_TRIM_BASE_PALETTE_ENTRY: &str = "assets/minecraft/textures/palettes/trim_base.png";

/// 单个盔甲材质在 `.jar` 内发现的 ZIP 条目集合。
#[derive(Default)]
pub(super) struct DiscoveredMaterial {
    pub(super) layer1: Option<String>,
    pub(super) layer1_overlay: Option<String>,
    pub(super) layer2: Option<String>,
    pub(super) layer2_overlay: Option<String>,
}

/// 单个纹饰图案在 `.jar` 内发现的 ZIP 条目集合。
#[derive(Default)]
pub(super) struct DiscoveredTrimPattern {
    pub(super) layer1: Option<String>,
    pub(super) layer2: Option<String>,
}

/// 单个纹饰材料在 `.jar` 内发现的 ZIP 条目集合。
#[derive(Default)]
pub(super) struct DiscoveredTrimMaterial {
    pub(super) palette: Option<String>,
    pub(super) darker_palette: Option<String>,
}

/// 从单个 `.jar` 扫描到的待提取资产索引。
#[derive(Default)]
pub(super) struct JarAssetIndex {
    pub(super) materials: BTreeMap<String, DiscoveredMaterial>,
    pub(super) trim_patterns: BTreeMap<String, DiscoveredTrimPattern>,
    pub(super) trim_materials: BTreeMap<String, DiscoveredTrimMaterial>,
    pub(super) trim_base_palette: Option<String>,
    pub(super) item_icons: HashSet<String>,
}

/// 遍历 ZIP 归档条目名，构建跨版本双路径资产索引。
pub(super) fn scan_jar_entries(archive: &ZipArchive<File>) -> JarAssetIndex {
    let mut index = JarAssetIndex::default();

    for raw_name in archive.file_names() {
        let Ok(name) = raw_name else {
            continue;
        };
        let name = name.as_ref();
        if let Some(stem) = strip_single_png_stem(name, NEW_ARMOR_LAYER1_PREFIX) {
            record_new_armor_entry(&mut index.materials, stem, name, true);
        } else if let Some(stem) = strip_single_png_stem(name, NEW_ARMOR_LAYER2_PREFIX) {
            record_new_armor_entry(&mut index.materials, stem, name, false);
        } else if let Some(stem) = strip_single_png_stem(name, LEGACY_ARMOR_PREFIX) {
            record_legacy_armor_entry(&mut index.materials, stem, name);
        } else if let Some(stem) = strip_single_png_stem(name, NEW_TRIM_LAYER1_PREFIX) {
            if is_valid_asset_id(stem) {
                index
                    .trim_patterns
                    .entry(stem.to_owned())
                    .or_default()
                    .layer1 = Some(name.to_owned());
            }
        } else if let Some(stem) = strip_single_png_stem(name, NEW_TRIM_LAYER2_PREFIX) {
            if is_valid_asset_id(stem) {
                index
                    .trim_patterns
                    .entry(stem.to_owned())
                    .or_default()
                    .layer2 = Some(name.to_owned());
            }
        } else if let Some(stem) = strip_single_png_stem(name, LEGACY_TRIM_PREFIX) {
            record_legacy_trim_entry(&mut index.trim_patterns, stem, name);
        } else if name == NEW_TRIM_BASE_PALETTE_ENTRY {
            index.trim_base_palette = Some(name.to_owned());
        } else if let Some(stem) = strip_single_png_stem(name, NEW_TRIM_PALETTE_PREFIX) {
            record_trim_palette_entry(&mut index, stem, name, true);
        } else if let Some(stem) = strip_single_png_stem(name, TRIM_PALETTE_PREFIX) {
            record_trim_palette_entry(&mut index, stem, name, false);
        } else if let Some(stem) = strip_single_png_stem(name, ITEM_ICON_PREFIX)
            && is_valid_asset_id(stem)
        {
            index.item_icons.insert(stem.to_owned());
        }
    }

    index
}

/// 记录 1.21.2+ 新路径盔甲贴图条目（优先覆盖旧路径）。
fn record_new_armor_entry(
    materials: &mut BTreeMap<String, DiscoveredMaterial>,
    stem: &str,
    zip_name: &str,
    is_layer1: bool,
) {
    let (raw_id, is_overlay) = match stem.strip_suffix("_overlay") {
        Some(base) => (base, true),
        None => (stem, false),
    };
    let id = normalize_material_id(raw_id);
    if !is_valid_asset_id(id) {
        return;
    }

    let entry = materials.entry(id.to_owned()).or_default();
    match (is_layer1, is_overlay) {
        (true, false) => entry.layer1 = Some(zip_name.to_owned()),
        (true, true) => entry.layer1_overlay = Some(zip_name.to_owned()),
        (false, false) => entry.layer2 = Some(zip_name.to_owned()),
        (false, true) => entry.layer2_overlay = Some(zip_name.to_owned()),
    }
}

/// 记录 1.20~1.21.1 旧路径盔甲贴图条目（不覆盖已发现的新路径）。
fn record_legacy_armor_entry(
    materials: &mut BTreeMap<String, DiscoveredMaterial>,
    stem: &str,
    zip_name: &str,
) {
    let (raw_id, slot) = if let Some(base) = stem.strip_suffix("_layer_1_overlay") {
        (base, 1_u8)
    } else if let Some(base) = stem.strip_suffix("_layer_2_overlay") {
        (base, 3_u8)
    } else if let Some(base) = stem.strip_suffix("_layer_1") {
        (base, 0_u8)
    } else if let Some(base) = stem.strip_suffix("_layer_2") {
        (base, 2_u8)
    } else {
        return;
    };

    let id = normalize_material_id(raw_id);
    if !is_valid_asset_id(id) {
        return;
    }

    let entry = materials.entry(id.to_owned()).or_default();
    match slot {
        0 => {
            entry.layer1.get_or_insert_with(|| zip_name.to_owned());
        }
        1 => {
            entry
                .layer1_overlay
                .get_or_insert_with(|| zip_name.to_owned());
        }
        2 => {
            entry.layer2.get_or_insert_with(|| zip_name.to_owned());
        }
        _ => {
            entry
                .layer2_overlay
                .get_or_insert_with(|| zip_name.to_owned());
        }
    }
}

/// 记录 1.20~1.21.1 旧路径纹饰遮罩条目（不覆盖已发现的新路径）。
fn record_legacy_trim_entry(
    patterns: &mut BTreeMap<String, DiscoveredTrimPattern>,
    stem: &str,
    zip_name: &str,
) {
    if let Some(base) = stem.strip_suffix("_leggings") {
        if is_valid_asset_id(base) {
            patterns
                .entry(base.to_owned())
                .or_default()
                .layer2
                .get_or_insert_with(|| zip_name.to_owned());
        }
    } else if is_valid_asset_id(stem) {
        patterns
            .entry(stem.to_owned())
            .or_default()
            .layer1
            .get_or_insert_with(|| zip_name.to_owned());
    }
}

/// 记录纹饰基础调色板及各材料调色板条目（新路径优先于旧路径）。
fn record_trim_palette_entry(
    index: &mut JarAssetIndex,
    stem: &str,
    zip_name: &str,
    prefer_override: bool,
) {
    if stem == "trim_palette" || stem == "trim_base" {
        if prefer_override || index.trim_base_palette.is_none() {
            index.trim_base_palette = Some(zip_name.to_owned());
        }
        return;
    }

    if let Some(base) = stem.strip_suffix("_darker") {
        if is_valid_asset_id(base) {
            let slot = &mut index
                .trim_materials
                .entry(base.to_owned())
                .or_default()
                .darker_palette;
            if prefer_override || slot.is_none() {
                *slot = Some(zip_name.to_owned());
            }
        }
    } else if is_valid_asset_id(stem) {
        let slot = &mut index
            .trim_materials
            .entry(stem.to_owned())
            .or_default()
            .palette;
        if prefer_override || slot.is_none() {
            *slot = Some(zip_name.to_owned());
        }
    }
}

/// 剥离目录前缀与 `.png` 后缀，仅接受单层文件名（拒绝子目录嵌套）。
fn strip_single_png_stem<'a>(zip_name: &'a str, prefix: &str) -> Option<&'a str> {
    let rest = zip_name.strip_prefix(prefix)?;
    if rest.contains('/') {
        return None;
    }
    let stem = rest.strip_suffix(".png")?;
    if stem.is_empty() {
        return None;
    }
    Some(stem)
}

/// 规范化盔甲材质标识（如 1.21.2+ `turtle_scute` -> `turtle`）。
fn normalize_material_id(raw: &str) -> &str {
    match raw {
        "turtle_scute" => "turtle",
        other => other,
    }
}

/// 校验资产标识是否为跨平台安全的单段名称。
fn is_valid_asset_id(id: &str) -> bool {
    !id.is_empty() && validate_safe_id("armor_asset_id", id).is_ok()
}

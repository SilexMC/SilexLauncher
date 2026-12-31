//! 跨版本 Minecraft 客户端 `.jar` 盔甲、纹饰与物品图标动态扫描与提取器。

use std::collections::{BTreeMap, HashSet};
use std::fs::File;
use std::io::Read as _;
use std::path::{Path, PathBuf};

use zip::ZipArchive;

use crate::error::{CoreError, Result};
use crate::skin::armor::{
    ArmorCatalog, ArmorMaterialEntry, ArmorTrimMaterialEntry, ArmorTrimPatternEntry,
};
use crate::sys::fs::write_bytes_atomic;
use crate::sys::id::validate_safe_id;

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
/// 物品图标目录前缀。
const ITEM_ICON_PREFIX: &str = "assets/minecraft/textures/item/";

/// 原版经典盔甲材质展示阶梯顺序。
const VANILLA_MATERIAL_ORDER: &[&str] = &[
    "leather",
    "chainmail",
    "copper",
    "gold",
    "iron",
    "diamond",
    "netherite",
    "turtle",
];

/// 单个盔甲材质在 `.jar` 内发现的 ZIP 条目集合。
#[derive(Default)]
struct DiscoveredMaterial {
    layer1: Option<String>,
    layer1_overlay: Option<String>,
    layer2: Option<String>,
    layer2_overlay: Option<String>,
}

/// 单个纹饰图案在 `.jar` 内发现的 ZIP 条目集合。
#[derive(Default)]
struct DiscoveredTrimPattern {
    layer1: Option<String>,
    layer2: Option<String>,
}

/// 单个纹饰材料在 `.jar` 内发现的 ZIP 条目集合。
#[derive(Default)]
struct DiscoveredTrimMaterial {
    palette: Option<String>,
    darker_palette: Option<String>,
}

/// 从单个 `.jar` 扫描到的待提取资产索引。
#[derive(Default)]
struct JarAssetIndex {
    materials: BTreeMap<String, DiscoveredMaterial>,
    trim_patterns: BTreeMap<String, DiscoveredTrimPattern>,
    trim_materials: BTreeMap<String, DiscoveredTrimMaterial>,
    trim_base_palette: Option<String>,
    item_icons: HashSet<String>,
}

/// 从指定客户端 `.jar` 提取盔甲、纹饰及物品图标到 `cache_dir`。
///
/// 若 `.jar` 损坏无法作为 ZIP 打开，或不包含任何有效盔甲贴图，则返回 `Ok(None)`，
/// 以便调用方继续回退尝试其他候选版本。
pub(super) fn extract_catalog_from_jar(
    jar_path: &Path,
    version_id: &str,
    cache_dir: &Path,
) -> Result<Option<ArmorCatalog>> {
    let file = File::open(jar_path).map_err(|source| CoreError::io(jar_path, source))?;
    let Ok(mut archive) = ZipArchive::new(file) else {
        tracing::debug!(path = %jar_path.display(), "无法作为 ZIP 归档读取，跳过该候选");
        return Ok(None);
    };

    let index = scan_jar_entries(&archive);
    if index.materials.is_empty() {
        return Ok(None);
    }

    let trim_base_palette = match index.trim_base_palette.as_deref() {
        Some(zip_entry) => Some(extract_entry(
            &mut archive,
            zip_entry,
            &cache_dir
                .join("trims")
                .join("palettes")
                .join("trim_palette.png"),
        )?),
        None => None,
    };

    let mut extracted_items = HashSet::new();
    let mut materials = extract_materials(&mut archive, &index, cache_dir, &mut extracted_items)?;
    if materials.is_empty() {
        return Ok(None);
    }
    materials.sort_by(|a, b| compare_material_ids(&a.id, &b.id));

    let mut trim_patterns =
        extract_trim_patterns(&mut archive, &index, cache_dir, &mut extracted_items)?;
    trim_patterns.sort_by(|a, b| a.id.cmp(&b.id));

    let mut trim_materials =
        extract_trim_materials(&mut archive, &index, cache_dir, &mut extracted_items)?;
    trim_materials.sort_by(|a, b| a.id.cmp(&b.id));

    Ok(Some(ArmorCatalog {
        source_version: version_id.to_owned(),
        cache_dir: cache_dir.to_path_buf(),
        trim_base_palette,
        materials,
        trim_patterns,
        trim_materials,
    }))
}

/// 遍历 ZIP 归档条目名，构建跨版本双路径资产索引。
fn scan_jar_entries(archive: &ZipArchive<File>) -> JarAssetIndex {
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

/// 提取全部已发现的盔甲材质贴图及 4 槽位物品图标。
fn extract_materials(
    archive: &mut ZipArchive<File>,
    index: &JarAssetIndex,
    cache_dir: &Path,
    extracted_items: &mut HashSet<String>,
) -> Result<Vec<ArmorMaterialEntry>> {
    let armor_dir = cache_dir.join("armor");
    let mut out = Vec::with_capacity(index.materials.len());

    for (id, discovered) in &index.materials {
        if discovered.layer1.is_none() && discovered.layer2.is_none() {
            continue;
        }

        let layer1_path = extract_optional_entry(
            archive,
            discovered.layer1.as_deref(),
            &armor_dir.join(format!("{id}_layer1.png")),
        )?;
        let layer1_overlay_path = extract_optional_entry(
            archive,
            discovered.layer1_overlay.as_deref(),
            &armor_dir.join(format!("{id}_layer1_overlay.png")),
        )?;
        let layer2_path = extract_optional_entry(
            archive,
            discovered.layer2.as_deref(),
            &armor_dir.join(format!("{id}_layer2.png")),
        )?;
        let layer2_overlay_path = extract_optional_entry(
            archive,
            discovered.layer2_overlay.as_deref(),
            &armor_dir.join(format!("{id}_layer2_overlay.png")),
        )?;

        let dyeable =
            id == "leather" || layer1_overlay_path.is_some() || layer2_overlay_path.is_some();

        let item_prefix = match id.as_str() {
            "gold" => "golden",
            other => other,
        };
        let slot_suffixes = ["helmet", "chestplate", "leggings", "boots"];
        let mut slot_icons: [Option<PathBuf>; 4] = [None, None, None, None];
        for (slot_idx, suffix) in slot_suffixes.iter().enumerate() {
            let stem = format!("{item_prefix}_{suffix}");
            slot_icons[slot_idx] = if dyeable {
                extract_tinted_item_icon_if_present(
                    archive,
                    index,
                    &stem,
                    cache_dir,
                    extracted_items,
                )?
            } else {
                extract_item_icon_if_present(archive, index, &stem, cache_dir, extracted_items)?
            };
        }

        let helmet_only = id == "turtle" || (layer2_path.is_none() && layer1_path.is_some());

        out.push(ArmorMaterialEntry {
            id: id.clone(),
            layer1_path,
            layer1_overlay_path,
            layer2_path,
            layer2_overlay_path,
            helmet_only,
            dyeable,
            slot_icons,
        });
    }

    Ok(out)
}

/// 提取全部已发现的纹饰图案灰度遮罩及锻造模板物品图标。
fn extract_trim_patterns(
    archive: &mut ZipArchive<File>,
    index: &JarAssetIndex,
    cache_dir: &Path,
    extracted_items: &mut HashSet<String>,
) -> Result<Vec<ArmorTrimPatternEntry>> {
    let patterns_dir = cache_dir.join("trims").join("patterns");
    let mut out = Vec::with_capacity(index.trim_patterns.len());

    for (id, discovered) in &index.trim_patterns {
        let Some(layer1_zip) = discovered.layer1.as_deref() else {
            continue;
        };
        let layer1_mask_path = extract_entry(
            archive,
            layer1_zip,
            &patterns_dir.join(format!("{id}_layer1.png")),
        )?;
        let layer2_mask_path = extract_optional_entry(
            archive,
            discovered.layer2.as_deref(),
            &patterns_dir.join(format!("{id}_layer2.png")),
        )?;
        let icon_stem = format!("{id}_armor_trim_smithing_template");
        let icon_path =
            extract_item_icon_if_present(archive, index, &icon_stem, cache_dir, extracted_items)?;

        out.push(ArmorTrimPatternEntry {
            id: id.clone(),
            layer1_mask_path,
            layer2_mask_path,
            icon_path,
        });
    }

    Ok(out)
}

/// 提取全部已发现的纹饰调色板（含深色变体）及对应矿锭/宝石物品图标。
fn extract_trim_materials(
    archive: &mut ZipArchive<File>,
    index: &JarAssetIndex,
    cache_dir: &Path,
    extracted_items: &mut HashSet<String>,
) -> Result<Vec<ArmorTrimMaterialEntry>> {
    let palettes_dir = cache_dir.join("trims").join("palettes");
    let mut out = Vec::with_capacity(index.trim_materials.len());

    for (id, discovered) in &index.trim_materials {
        let Some(palette_zip) = discovered.palette.as_deref() else {
            continue;
        };
        let palette_path = extract_entry(
            archive,
            palette_zip,
            &palettes_dir.join(format!("{id}.png")),
        )?;
        let darker_palette_path = extract_optional_entry(
            archive,
            discovered.darker_palette.as_deref(),
            &palettes_dir.join(format!("{id}_darker.png")),
        )?;
        let icon_path = resolve_trim_material_icon_stem(id, &index.item_icons)
            .map(|stem| {
                extract_item_icon_if_present(archive, index, &stem, cache_dir, extracted_items)
            })
            .transpose()?
            .flatten();

        out.push(ArmorTrimMaterialEntry {
            id: id.clone(),
            palette_path,
            darker_palette_path,
            icon_path,
        });
    }

    Ok(out)
}

/// 解析纹饰材料对应的物品图标词干名称。
fn resolve_trim_material_icon_stem(id: &str, item_icons: &HashSet<String>) -> Option<String> {
    let mapped = match id {
        "amethyst" => Some("amethyst_shard"),
        "copper" => Some("copper_ingot"),
        "gold" => Some("gold_ingot"),
        "iron" => Some("iron_ingot"),
        "lapis" => Some("lapis_lazuli"),
        "netherite" => Some("netherite_ingot"),
        "resin" => Some("resin_brick"),
        _ => None,
    };
    if let Some(stem) = mapped
        && item_icons.contains(stem)
    {
        return Some(stem.to_owned());
    }
    if item_icons.contains(id) {
        return Some(id.to_owned());
    }
    let ingot = format!("{id}_ingot");
    if item_icons.contains(&ingot) {
        return Some(ingot);
    }
    None
}

/// 若 ZIP 中存在可染色物品图标（如皮革护甲），预合成默认原色 `#A06540` 与不染色覆层后写入缓存。
fn extract_tinted_item_icon_if_present(
    archive: &mut ZipArchive<File>,
    index: &JarAssetIndex,
    stem: &str,
    cache_dir: &Path,
    extracted_items: &mut HashSet<String>,
) -> Result<Option<PathBuf>> {
    if !index.item_icons.contains(stem) {
        return Ok(None);
    }
    let dest = cache_dir.join("items").join(format!("{stem}.png"));
    if extracted_items.contains(stem) {
        return Ok(Some(dest));
    }
    let base_bytes = read_zip_entry_bytes(archive, &format!("{ITEM_ICON_PREFIX}{stem}.png"))?;
    let overlay_stem = format!("{stem}_overlay");
    let overlay_bytes = if index.item_icons.contains(&overlay_stem) {
        Some(read_zip_entry_bytes(
            archive,
            &format!("{ITEM_ICON_PREFIX}{overlay_stem}.png"),
        )?)
    } else {
        None
    };
    let final_bytes = silex_skin::compose_tinted_icon_png(
        &base_bytes,
        silex_skin::DEFAULT_LEATHER_COLOR,
        overlay_bytes.as_deref(),
    )
    .unwrap_or(base_bytes);
    write_bytes_atomic(&dest, &final_bytes)?;
    extracted_items.insert(stem.to_owned());
    Ok(Some(dest))
}

/// 若 ZIP 中存在指定物品图标，则按需提取并最近邻放大至高清缓存 `cache_dir/items/<stem>.png`（同批次去重）。
fn extract_item_icon_if_present(
    archive: &mut ZipArchive<File>,
    index: &JarAssetIndex,
    stem: &str,
    cache_dir: &Path,
    extracted_items: &mut HashSet<String>,
) -> Result<Option<PathBuf>> {
    if !index.item_icons.contains(stem) {
        return Ok(None);
    }
    let dest = cache_dir.join("items").join(format!("{stem}.png"));
    if extracted_items.contains(stem) {
        return Ok(Some(dest));
    }
    let zip_name = format!("{ITEM_ICON_PREFIX}{stem}.png");
    let raw_bytes = read_zip_entry_bytes(archive, &zip_name)?;
    let final_bytes = silex_skin::upscale_pixel_icon_png(&raw_bytes, 128).unwrap_or(raw_bytes);
    write_bytes_atomic(&dest, &final_bytes)?;
    extracted_items.insert(stem.to_owned());
    Ok(Some(dest))
}

/// 读取 ZIP 归档中单个条目的原始字节流。
fn read_zip_entry_bytes(archive: &mut ZipArchive<File>, zip_name: &str) -> Result<Vec<u8>> {
    let mut entry = archive
        .by_name(zip_name)
        .map_err(|err| CoreError::InvalidMetadata {
            detail: format!("failed to open zip entry '{zip_name}': {err}"),
        })?;
    let mut bytes = Vec::new();
    entry
        .read_to_end(&mut bytes)
        .map_err(|source| CoreError::io(Path::new(zip_name), source))?;
    Ok(bytes)
}

/// 提取可选的单个 ZIP 条目到目标路径。
fn extract_optional_entry(
    archive: &mut ZipArchive<File>,
    zip_name: Option<&str>,
    dest: &Path,
) -> Result<Option<PathBuf>> {
    match zip_name {
        Some(name) => extract_entry(archive, name, dest).map(Some),
        None => Ok(None),
    }
}

/// 从 ZIP 归档读取单个条目并以原子方式写入目标路径。
fn extract_entry(archive: &mut ZipArchive<File>, zip_name: &str, dest: &Path) -> Result<PathBuf> {
    let mut entry = archive
        .by_name(zip_name)
        .map_err(|err| CoreError::InvalidMetadata {
            detail: format!("failed to open zip entry '{zip_name}': {err}"),
        })?;
    let mut bytes = Vec::new();
    entry
        .read_to_end(&mut bytes)
        .map_err(|source| CoreError::io(dest, source))?;
    write_bytes_atomic(dest, &bytes)?;
    Ok(dest.to_path_buf())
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

/// 按原版经典材质阶梯排序，未知新材质按字母序追加在后。
fn compare_material_ids(a: &str, b: &str) -> std::cmp::Ordering {
    let rank_a = VANILLA_MATERIAL_ORDER.iter().position(|&item| item == a);
    let rank_b = VANILLA_MATERIAL_ORDER.iter().position(|&item| item == b);
    match (rank_a, rank_b) {
        (Some(ia), Some(ib)) => ia.cmp(&ib),
        (Some(_), None) => std::cmp::Ordering::Less,
        (None, Some(_)) => std::cmp::Ordering::Greater,
        (None, None) => a.cmp(b),
    }
}

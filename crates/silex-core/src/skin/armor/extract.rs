//! 跨版本 Minecraft 客户端 `.jar` 盔甲、纹饰与物品图标动态扫描与提取器。

mod index;

use std::collections::HashSet;
use std::fs::File;
use std::io::Read as _;
use std::path::{Path, PathBuf};

use zip::ZipArchive;

use self::index::{JarAssetIndex, scan_jar_entries};
use crate::error::{CoreError, Result};
use crate::skin::armor::{
    ArmorCatalog, ArmorMaterialEntry, ArmorTrimMaterialEntry, ArmorTrimPatternEntry,
};
use crate::sys::fs::write_bytes_atomic;

/// 物品图标目录前缀。
pub(super) const ITEM_ICON_PREFIX: &str = "assets/minecraft/textures/item/";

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
    .unwrap_or_else(|err| {
        tracing::debug!(%err, stem, "合成可染色物品图标失败，回退使用原始底图");
        base_bytes
    });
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
    let final_bytes = silex_skin::upscale_pixel_icon_png(&raw_bytes, 128).unwrap_or_else(|err| {
        tracing::debug!(%err, stem, "放大像素物品图标失败，回退使用原始图标");
        raw_bytes
    });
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

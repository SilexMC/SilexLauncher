//! `skin::armor` 模块单元测试（双世代 `.jar` 动态提取、版本优先级、缓存命中与路径边界校验）。

use std::fs::{self, File};
use std::io::Write as _;
use std::path::Path;

use uuid::Uuid;
use zip::ZipWriter;
use zip::write::SimpleFileOptions;

use super::*;
use crate::config::{LauncherPaths, StorageLayout};
use crate::error::{CoreError, Result};

struct TempWorkspace {
    root: PathBuf,
    paths: LauncherPaths,
}

impl TempWorkspace {
    fn new() -> Self {
        let root = std::env::temp_dir().join(format!("silex-armor-test-{}", Uuid::new_v4()));
        let paths = LauncherPaths::from_root(&root);
        Self { root, paths }
    }
}

impl Drop for TempWorkspace {
    fn drop(&mut self) {
        drop(fs::remove_dir_all(&self.root));
    }
}

fn write_test_jar(
    paths: &LauncherPaths,
    version_id: &str,
    entries: &[(&str, &[u8])],
) -> Result<PathBuf> {
    let version_dir = StorageLayout::new(&paths.data_dir)
        .shared_versions_dir()
        .join(version_id);
    fs::create_dir_all(&version_dir).map_err(|source| CoreError::io(&version_dir, source))?;

    let jar_path = version_dir.join(format!("{version_id}.jar"));
    let file = File::create(&jar_path).map_err(|source| CoreError::io(&jar_path, source))?;
    let mut writer = ZipWriter::new(file);
    let options = SimpleFileOptions::default();

    for &(name, data) in entries {
        writer
            .start_file(name, options)
            .map_err(|err| CoreError::InvalidMetadata {
                detail: format!("failed to add zip entry '{name}': {err}"),
            })?;
        writer
            .write_all(data)
            .map_err(|source| CoreError::io(&jar_path, source))?;
    }

    writer.finish().map_err(|err| CoreError::InvalidMetadata {
        detail: format!("failed to finish zip '{}': {err}", jar_path.display()),
    })?;
    Ok(jar_path)
}

fn legacy_1_20_4_entries() -> Vec<(&'static str, &'static [u8])> {
    vec![
        (
            "assets/minecraft/textures/models/armor/leather_layer_1.png",
            b"png-leather-l1",
        ),
        (
            "assets/minecraft/textures/models/armor/leather_layer_1_overlay.png",
            b"png-leather-l1-ov",
        ),
        (
            "assets/minecraft/textures/models/armor/leather_layer_2.png",
            b"png-leather-l2",
        ),
        (
            "assets/minecraft/textures/models/armor/leather_layer_2_overlay.png",
            b"png-leather-l2-ov",
        ),
        (
            "assets/minecraft/textures/models/armor/gold_layer_1.png",
            b"png-gold-l1",
        ),
        (
            "assets/minecraft/textures/models/armor/gold_layer_2.png",
            b"png-gold-l2",
        ),
        (
            "assets/minecraft/textures/models/armor/turtle_layer_1.png",
            b"png-turtle-l1",
        ),
        (
            "assets/minecraft/textures/trims/models/armor/coast.png",
            b"png-trim-coast-l1",
        ),
        (
            "assets/minecraft/textures/trims/models/armor/coast_leggings.png",
            b"png-trim-coast-l2",
        ),
        (
            "assets/minecraft/textures/trims/color_palettes/trim_palette.png",
            b"png-base-palette",
        ),
        (
            "assets/minecraft/textures/trims/color_palettes/diamond.png",
            b"png-pal-diamond",
        ),
        (
            "assets/minecraft/textures/trims/color_palettes/diamond_darker.png",
            b"png-pal-diamond-dark",
        ),
        (
            "assets/minecraft/textures/trims/color_palettes/amethyst.png",
            b"png-pal-amethyst",
        ),
        (
            "assets/minecraft/textures/item/golden_helmet.png",
            b"png-icon-gold-helm",
        ),
        (
            "assets/minecraft/textures/item/golden_chestplate.png",
            b"png-icon-gold-chest",
        ),
        (
            "assets/minecraft/textures/item/golden_leggings.png",
            b"png-icon-gold-legs",
        ),
        (
            "assets/minecraft/textures/item/golden_boots.png",
            b"png-icon-gold-boots",
        ),
        (
            "assets/minecraft/textures/item/turtle_helmet.png",
            b"png-icon-turtle-helm",
        ),
        (
            "assets/minecraft/textures/item/coast_armor_trim_smithing_template.png",
            b"png-icon-coast-tpl",
        ),
        (
            "assets/minecraft/textures/item/amethyst_shard.png",
            b"png-icon-amethyst",
        ),
        (
            "assets/minecraft/textures/item/diamond.png",
            b"png-icon-diamond",
        ),
    ]
}

fn modern_1_21_4_entries() -> Vec<(&'static str, &'static [u8])> {
    vec![
        (
            "assets/minecraft/textures/entity/equipment/humanoid/leather.png",
            b"png-214-leather-l1",
        ),
        (
            "assets/minecraft/textures/entity/equipment/humanoid/leather_overlay.png",
            b"png-214-leather-l1-ov",
        ),
        (
            "assets/minecraft/textures/entity/equipment/humanoid_leggings/leather.png",
            b"png-214-leather-l2",
        ),
        (
            "assets/minecraft/textures/entity/equipment/humanoid_leggings/leather_overlay.png",
            b"png-214-leather-l2-ov",
        ),
        (
            "assets/minecraft/textures/entity/equipment/humanoid/diamond.png",
            b"png-214-diamond-l1",
        ),
        (
            "assets/minecraft/textures/entity/equipment/humanoid_leggings/diamond.png",
            b"png-214-diamond-l2",
        ),
        (
            "assets/minecraft/textures/entity/equipment/humanoid/turtle_scute.png",
            b"png-214-turtle-l1",
        ),
        (
            "assets/minecraft/textures/entity/equipment/humanoid/enderite.png",
            b"png-214-enderite-l1",
        ),
        (
            "assets/minecraft/textures/entity/equipment/humanoid_leggings/enderite.png",
            b"png-214-enderite-l2",
        ),
        (
            "assets/minecraft/textures/trims/entity/humanoid/bolt.png",
            b"png-214-trim-bolt-l1",
        ),
        (
            "assets/minecraft/textures/trims/entity/humanoid_leggings/bolt.png",
            b"png-214-trim-bolt-l2",
        ),
        (
            "assets/minecraft/textures/trims/entity/humanoid/prism.png",
            b"png-214-trim-prism-l1",
        ),
        (
            "assets/minecraft/textures/trims/entity/humanoid_leggings/prism.png",
            b"png-214-trim-prism-l2",
        ),
        (
            "assets/minecraft/textures/trims/color_palettes/trim_palette.png",
            b"png-214-base-palette",
        ),
        (
            "assets/minecraft/textures/trims/color_palettes/resin.png",
            b"png-214-pal-resin",
        ),
        (
            "assets/minecraft/textures/trims/color_palettes/mithril.png",
            b"png-214-pal-mithril",
        ),
        (
            "assets/minecraft/textures/trims/color_palettes/mithril_darker.png",
            b"png-214-pal-mithril-dark",
        ),
        (
            "assets/minecraft/textures/item/turtle_helmet.png",
            b"png-214-icon-turtle",
        ),
        (
            "assets/minecraft/textures/item/resin_brick.png",
            b"png-214-icon-resin",
        ),
        (
            "assets/minecraft/textures/item/mithril_ingot.png",
            b"png-214-icon-mithril",
        ),
        (
            "assets/minecraft/textures/item/prism_armor_trim_smithing_template.png",
            b"png-214-icon-prism",
        ),
    ]
}

#[test]
fn armor_catalog_returns_none_when_no_valid_jar_exists() -> Result<()> {
    let ws = TempWorkspace::new();
    assert_eq!(load_or_extract_armor_catalog(&ws.paths, None)?, None);

    // 仅存在不含盔甲贴图的空 .jar 时同样返回 None
    let _ = write_test_jar(
        &ws.paths,
        "1.21.4",
        &[("META-INF/MANIFEST.MF", b"Manifest-Version: 1.0\n")],
    )?;
    assert_eq!(load_or_extract_armor_catalog(&ws.paths, None)?, None);
    Ok(())
}

fn assert_legacy_materials(materials: &[ArmorMaterialEntry]) {
    let ids: Vec<&str> = materials.iter().map(|m| m.id.as_str()).collect();
    assert_eq!(ids, vec!["leather", "gold", "turtle"]);

    let leather = &materials[0];
    assert!(leather.dyeable);
    assert!(!leather.helmet_only);
    assert!(leather.layer1_path.is_some());
    assert!(leather.layer1_overlay_path.is_some());
    assert!(leather.layer2_path.is_some());
    assert!(leather.layer2_overlay_path.is_some());

    let gold = &materials[1];
    assert!(!gold.dyeable);
    assert!(!gold.helmet_only);
    assert!(gold.slot_icons.iter().all(Option::is_some));

    let turtle = &materials[2];
    assert!(turtle.helmet_only);
    assert!(turtle.layer2_path.is_none());
    assert!(turtle.slot_icons[0].is_some());
    assert!(turtle.slot_icons[1..].iter().all(Option::is_none));
}

fn assert_legacy_trims(catalog: &ArmorCatalog) {
    assert_eq!(catalog.trim_patterns.len(), 1);
    let coast = &catalog.trim_patterns[0];
    assert_eq!(coast.id, "coast");
    assert!(coast.layer1_mask_path.is_file());
    assert!(coast.layer2_mask_path.as_deref().is_some_and(Path::is_file));
    assert!(coast.icon_path.as_deref().is_some_and(Path::is_file));

    let trim_mat_ids: Vec<&str> = catalog
        .trim_materials
        .iter()
        .map(|m| m.id.as_str())
        .collect();
    assert_eq!(trim_mat_ids, vec!["amethyst", "diamond"]);
    assert!(catalog.trim_materials[0].icon_path.is_some());
    assert!(catalog.trim_materials[0].darker_palette_path.is_none());
    assert!(catalog.trim_materials[1].darker_palette_path.is_some());
    assert!(catalog.trim_materials[1].icon_path.is_some());
}

#[test]
fn armor_catalog_extracts_legacy_1_20_4_layout() -> Result<()> {
    let ws = TempWorkspace::new();
    let _ = write_test_jar(&ws.paths, "1.20.4", &legacy_1_20_4_entries())?;

    let Some(catalog) = load_or_extract_armor_catalog(&ws.paths, None)? else {
        return Err(CoreError::InvalidMetadata {
            detail: "expected Some(ArmorCatalog) for 1.20.4".to_owned(),
        });
    };

    assert_eq!(catalog.source_version, "1.20.4");
    assert!(
        catalog
            .trim_base_palette
            .as_deref()
            .is_some_and(Path::is_file)
    );
    assert_legacy_materials(&catalog.materials);
    assert_legacy_trims(&catalog);
    Ok(())
}

#[test]
fn armor_catalog_prefers_highest_version_and_supports_preferred_override() -> Result<()> {
    let ws = TempWorkspace::new();
    let _ = write_test_jar(&ws.paths, "1.20.4", &legacy_1_20_4_entries())?;
    let _ = write_test_jar(&ws.paths, "1.21.4", &modern_1_21_4_entries())?;

    // 自动挑选更高版本 1.21.4
    let Some(modern) = load_or_extract_armor_catalog(&ws.paths, None)? else {
        return Err(CoreError::InvalidMetadata {
            detail: "expected Some(ArmorCatalog) for 1.21.4".to_owned(),
        });
    };
    assert_eq!(modern.source_version, "1.21.4");

    let ids: Vec<&str> = modern.materials.iter().map(|m| m.id.as_str()).collect();
    assert_eq!(ids, vec!["leather", "diamond", "turtle", "enderite"]);

    let turtle = &modern.materials[2];
    assert_eq!(turtle.id, "turtle");
    assert!(turtle.helmet_only);
    assert!(turtle.slot_icons[0].is_some());

    let pattern_ids: Vec<&str> = modern.trim_patterns.iter().map(|p| p.id.as_str()).collect();
    assert_eq!(pattern_ids, vec!["bolt", "prism"]);
    assert!(modern.trim_patterns[1].icon_path.is_some());

    let trim_mat_ids: Vec<&str> = modern
        .trim_materials
        .iter()
        .map(|m| m.id.as_str())
        .collect();
    assert_eq!(trim_mat_ids, vec!["mithril", "resin"]);
    assert!(modern.trim_materials[0].darker_palette_path.is_some());
    assert!(modern.trim_materials[0].icon_path.is_some());
    assert!(modern.trim_materials[1].icon_path.is_some());

    // 显式指定 preferred_version 覆写回退到 1.20.4
    let Some(legacy) = load_or_extract_armor_catalog(&ws.paths, Some("1.20.4"))? else {
        return Err(CoreError::InvalidMetadata {
            detail: "expected Some(ArmorCatalog) for preferred 1.20.4".to_owned(),
        });
    };
    assert_eq!(legacy.source_version, "1.20.4");
    Ok(())
}

#[test]
fn armor_catalog_hits_cache_and_guards_png_reader() -> Result<()> {
    let ws = TempWorkspace::new();
    let _ = write_test_jar(&ws.paths, "1.21.4", &modern_1_21_4_entries())?;

    let Some(first) = load_or_extract_armor_catalog(&ws.paths, None)? else {
        return Err(CoreError::InvalidMetadata {
            detail: "expected initial extraction".to_owned(),
        });
    };

    let Some(diamond_l1) = first
        .materials
        .iter()
        .find(|m| m.id == "diamond")
        .and_then(|m| m.layer1_path.clone())
    else {
        return Err(CoreError::InvalidMetadata {
            detail: "missing diamond layer1 path".to_owned(),
        });
    };

    // 首次读取内容应与源 JAR 一致
    let initial_bytes = read_cached_armor_png(&first, &diamond_l1)?;
    assert_eq!(initial_bytes, b"png-214-diamond-l1");

    // 写入哨兵字节（不改动源 JAR），验证二次调用直接命中缓存而不重新解压覆盖
    fs::write(&diamond_l1, b"sentinel-cached")
        .map_err(|source| CoreError::io(&diamond_l1, source))?;

    let Some(second) = load_or_extract_armor_catalog(&ws.paths, None)? else {
        return Err(CoreError::InvalidMetadata {
            detail: "expected cached catalog".to_owned(),
        });
    };
    assert_eq!(first, second);
    let cached_bytes = read_cached_armor_png(&second, &diamond_l1)?;
    assert_eq!(cached_bytes, b"sentinel-cached");

    // 越界读取缓存目录外文件必须被拒绝
    let outside_file = ws.root.join("outside.png");
    fs::write(&outside_file, b"secret").map_err(|source| CoreError::io(&outside_file, source))?;
    let err = read_cached_armor_png(&second, &outside_file);
    assert!(matches!(err, Err(CoreError::InvalidConfig { .. })));
    Ok(())
}

#[test]
fn armor_catalog_prefers_release_over_weekly_snapshots_and_handles_year_versions() -> Result<()> {
    // 1. 存在老/新周快照（19w34a / 24w14a）与正式版（1.21.4）时，正式版必须排在周快照之前
    let ws = TempWorkspace::new();
    let _ = write_test_jar(&ws.paths, "19w34a", &legacy_1_20_4_entries())?;
    let _ = write_test_jar(&ws.paths, "24w14a", &legacy_1_20_4_entries())?;
    let _ = write_test_jar(&ws.paths, "1.21.4", &modern_1_21_4_entries())?;

    let Some(picked) = load_or_extract_armor_catalog(&ws.paths, None)? else {
        return Err(CoreError::InvalidMetadata {
            detail: "expected 1.21.4 over weekly snapshots".to_owned(),
        });
    };
    assert_eq!(picked.source_version, "1.21.4");

    // 2. 新世代点分年份版本（26.1）高于 1.21.4，且正式版高于同号快照（26.1-snapshot-1）
    let _ = write_test_jar(&ws.paths, "26.1-snapshot-1", &legacy_1_20_4_entries())?;
    let _ = write_test_jar(&ws.paths, "26.1", &modern_1_21_4_entries())?;
    let Some(picked_year) = load_or_extract_armor_catalog(&ws.paths, None)? else {
        return Err(CoreError::InvalidMetadata {
            detail: "expected 26.1 over 1.21.4 and 26.1-snapshot-1".to_owned(),
        });
    };
    assert_eq!(picked_year.source_version, "26.1");

    // 3. 仅存在周快照时，按年份与周数降序挑选最新周快照
    let ws_snap = TempWorkspace::new();
    let _ = write_test_jar(&ws_snap.paths, "19w34a", &legacy_1_20_4_entries())?;
    let _ = write_test_jar(&ws_snap.paths, "24w14a", &modern_1_21_4_entries())?;
    let Some(picked_snap) = load_or_extract_armor_catalog(&ws_snap.paths, None)? else {
        return Err(CoreError::InvalidMetadata {
            detail: "expected 24w14a over 19w34a".to_owned(),
        });
    };
    assert_eq!(picked_snap.source_version, "24w14a");
    Ok(())
}

//! Step 05 集成测试：6 类本地归档元数据解析与损坏归档容错回退。

use std::error::Error;
use std::io::{Cursor, Write as _};

use silex_content::store::{
    ResourceKind, ResourceManager, fallback_display_name, parse_metadata_from_bytes,
};
use silex_core::platform::config::StorageLayout;
use zip::ZipWriter;
use zip::write::SimpleFileOptions;

type TestResult = Result<(), Box<dyn Error>>;

/// 构造内存 ZIP 夹具的便捷函数。
fn build_zip(entries: &[(&str, &[u8])]) -> Result<Vec<u8>, Box<dyn Error>> {
    let mut cursor = Cursor::new(Vec::new());
    {
        let mut writer = ZipWriter::new(&mut cursor);
        let options = SimpleFileOptions::default();
        for (name, content) in entries {
            writer.start_file(*name, options)?;
            writer.write_all(content)?;
        }
        writer.finish()?;
    }
    Ok(cursor.into_inner())
}

#[test]
fn parses_fabric_mod_json() -> TestResult {
    let json = r#"{
        "schemaVersion": 1,
        "id": "sodium",
        "version": "0.6.0+mc1.21",
        "name": "Sodium",
        "description": "Modern rendering engine for Minecraft",
        "authors": ["jellysquid3", { "name": "IMS212" }],
        "icon": "assets/sodium/icon.png"
    }"#;
    let bytes = build_zip(&[("fabric.mod.json", json.as_bytes())])?;
    let meta = parse_metadata_from_bytes(&bytes, "sodium-fabric-0.6.0.jar");

    assert_eq!(meta.kind, ResourceKind::Mod);
    assert_eq!(meta.id.as_deref(), Some("sodium"));
    assert_eq!(meta.name, "Sodium");
    assert_eq!(meta.version.as_deref(), Some("0.6.0+mc1.21"));
    assert_eq!(
        meta.description.as_deref(),
        Some("Modern rendering engine for Minecraft")
    );
    assert_eq!(meta.authors, vec!["jellysquid3", "IMS212"]);
    assert_eq!(meta.loader.as_deref(), Some("fabric"));
    assert_eq!(meta.icon_path.as_deref(), Some("assets/sodium/icon.png"));
    Ok(())
}

#[test]
fn parses_neoforge_mods_toml_with_manifest_version_fallback() -> TestResult {
    let toml = r#"
modLoader = "javafml"
loaderVersion = "[4,)"
license = "MIT"

[[mods]]
modId = "jei"
version = "${file.jarVersion}"
displayName = "Just Enough Items"
authors = "mezz, SilexTeam"
description = "View Items and Recipes"
logoFile = "logo.png"
"#;
    let manifest = "Manifest-Version: 1.0\r\nImplementation-Version: 19.8.2.99\r\n";
    let bytes = build_zip(&[
        ("META-INF/neoforge.mods.toml", toml.as_bytes()),
        ("META-INF/MANIFEST.MF", manifest.as_bytes()),
    ])?;
    let meta = parse_metadata_from_bytes(&bytes, "jei-neoforge.jar");

    assert_eq!(meta.kind, ResourceKind::Mod);
    assert_eq!(meta.id.as_deref(), Some("jei"));
    assert_eq!(meta.name, "Just Enough Items");
    assert_eq!(meta.version.as_deref(), Some("19.8.2.99"));
    assert_eq!(meta.authors, vec!["mezz", "SilexTeam"]);
    assert_eq!(meta.loader.as_deref(), Some("neoforge"));
    assert_eq!(meta.icon_path.as_deref(), Some("logo.png"));
    Ok(())
}

#[test]
fn parses_forge_mods_toml() -> TestResult {
    let toml = r#"
[[mods]]
modId = "create"
version = "0.5.1.f"
displayName = "Create"
authors = ["simibubi"]
description = "Aesthetic Technology"
"#;
    let bytes = build_zip(&[("META-INF/mods.toml", toml.as_bytes())])?;
    let meta = parse_metadata_from_bytes(&bytes, "create-1.20.1.jar");

    assert_eq!(meta.kind, ResourceKind::Mod);
    assert_eq!(meta.id.as_deref(), Some("create"));
    assert_eq!(meta.name, "Create");
    assert_eq!(meta.version.as_deref(), Some("0.5.1.f"));
    assert_eq!(meta.authors, vec!["simibubi"]);
    assert_eq!(meta.loader.as_deref(), Some("forge"));
    Ok(())
}

#[test]
fn parses_legacy_mcmod_info_array_and_object_variants() -> TestResult {
    let legacy_array = r#"[{
        "modid": "ic2",
        "name": "IndustrialCraft 2",
        "version": "2.8.222",
        "description": "Industrial age mod",
        "authorList": ["Player", "Aroma1997"],
        "logoFile": "ic2_logo.png"
    }]"#;
    let bytes = build_zip(&[("mcmod.info", legacy_array.as_bytes())])?;
    let meta = parse_metadata_from_bytes(&bytes, "industrialcraft-2.jar");
    assert_eq!(meta.kind, ResourceKind::Mod);
    assert_eq!(meta.id.as_deref(), Some("ic2"));
    assert_eq!(meta.name, "IndustrialCraft 2");
    assert_eq!(meta.authors, vec!["Player", "Aroma1997"]);
    assert_eq!(meta.loader.as_deref(), Some("forge"));

    let legacy_obj = r#"{
        "modListVersion": 2,
        "modList": [{
            "modid": "thaumcraft",
            "name": "Thaumcraft",
            "version": "6.1"
        }]
    }"#;
    let bytes_obj = build_zip(&[("mcmod.info", legacy_obj.as_bytes())])?;
    let meta_obj = parse_metadata_from_bytes(&bytes_obj, "thaumcraft.jar");
    assert_eq!(meta_obj.id.as_deref(), Some("thaumcraft"));
    assert_eq!(meta_obj.name, "Thaumcraft");
    assert_eq!(meta_obj.version.as_deref(), Some("6.1"));
    Ok(())
}

#[test]
fn parses_pack_mcmeta_for_resource_pack_and_data_pack() -> TestResult {
    let rp_mcmeta = r#"{
        "pack": {
            "pack_format": 34,
            "description": { "text": "Faithful 32x Textures" }
        }
    }"#;
    let rp_bytes = build_zip(&[
        ("pack.mcmeta", rp_mcmeta.as_bytes()),
        ("pack.png", b"png-bytes"),
        ("assets/minecraft/textures/block/stone.png", b"stone"),
    ])?;
    let rp_meta = parse_metadata_from_bytes(&rp_bytes, "Faithful-32x.zip.disabled");
    assert_eq!(rp_meta.kind, ResourceKind::ResourcePack);
    assert_eq!(rp_meta.name, "Faithful-32x");
    assert_eq!(rp_meta.pack_format, Some(34));
    assert_eq!(
        rp_meta.description.as_deref(),
        Some("Faithful 32x Textures")
    );
    assert_eq!(rp_meta.icon_path.as_deref(), Some("pack.png"));

    let dp_mcmeta = r#"{
        "pack": {
            "pack_format": 48,
            "description": "Terralith Worldgen"
        }
    }"#;
    let dp_bytes = build_zip(&[
        ("pack.mcmeta", dp_mcmeta.as_bytes()),
        ("data/terralith/worldgen/biome/alpha.json", b"{}"),
    ])?;
    let dp_meta = parse_metadata_from_bytes(&dp_bytes, "Terralith_v2.5.zip");
    assert_eq!(dp_meta.kind, ResourceKind::DataPack);
    assert_eq!(dp_meta.name, "Terralith_v2.5");
    assert_eq!(dp_meta.pack_format, Some(48));
    assert_eq!(dp_meta.description.as_deref(), Some("Terralith Worldgen"));
    Ok(())
}

#[test]
fn detects_shader_pack_and_handles_corrupted_archives_safely() -> TestResult {
    let shader_bytes = build_zip(&[
        (
            "ComplementaryUnbound/shaders/shaders.properties",
            b"clouds=true",
        ),
        ("ComplementaryUnbound/shaders/final.fsh", b"void main() {}"),
    ])?;
    let shader_meta = parse_metadata_from_bytes(&shader_bytes, "ComplementaryUnbound_r5.zip");
    assert_eq!(shader_meta.kind, ResourceKind::ShaderPack);
    assert_eq!(shader_meta.name, "ComplementaryUnbound_r5");

    // 畸形 JSON 归档与完全非 ZIP 二进制文件必须安全降级回退，不 panic
    let malformed_zip = build_zip(&[("fabric.mod.json", b"{ broken json !!!")])?;
    let degraded = parse_metadata_from_bytes(&malformed_zip, "broken-mod.jar");
    assert_eq!(degraded.kind, ResourceKind::Unknown);
    assert_eq!(degraded.name, "broken-mod");

    let garbage =
        parse_metadata_from_bytes(b"not-a-zip-archive-at-all", "random-file.jar.disabled");
    assert_eq!(garbage.kind, ResourceKind::Unknown);
    assert_eq!(garbage.name, "random-file");
    assert_eq!(fallback_display_name("example.zip.disabled"), "example");
    Ok(())
}

#[test]
fn read_blob_icon_bytes_reads_valid_entry_and_blocks_traversal() -> TestResult {
    let tmp = std::env::temp_dir().join(format!("silex-icon-test-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&tmp)?;
    let _cleanup = TempDirGuard(tmp.clone());

    let mgr = ResourceManager::open(StorageLayout::new(tmp.join("store")))?;
    let icon_payload = b"\x89PNG\r\n\x1a\nfake-icon-bytes";
    let zip_bytes = build_zip(&[
        ("fabric.mod.json", br#"{"id":"demo","name":"Demo"}"#),
        ("assets/demo/icon.png", icon_payload),
    ])?;
    let jar_path = tmp.join("demo.jar");
    std::fs::write(&jar_path, &zip_bytes)?;
    let (indexed, _) = mgr.ingest_file(&jar_path, Some(ResourceKind::Mod))?;

    let read_ok = mgr.read_blob_icon_bytes(&indexed.hashes.sha256, "assets/demo/icon.png")?;
    assert_eq!(read_ok.as_deref(), Some(icon_payload.as_slice()));

    let read_leading_slash =
        mgr.read_blob_icon_bytes(&indexed.hashes.sha256, "/assets/demo/icon.png")?;
    assert_eq!(read_leading_slash.as_deref(), Some(icon_payload.as_slice()));

    assert!(
        mgr.read_blob_icon_bytes(&indexed.hashes.sha256, "assets/demo/missing.png")?
            .is_none()
    );
    assert!(
        mgr.read_blob_icon_bytes(&indexed.hashes.sha256, "../escape.png")?
            .is_none()
    );
    assert!(
        mgr.read_blob_icon_bytes(&indexed.hashes.sha256, "C:\\Windows\\win.ini")?
            .is_none()
    );
    Ok(())
}

#[test]
fn storage_stats_tracks_referenced_and_orphan_blobs_across_gc() -> TestResult {
    use silex_core::instance::CreateInstanceRequest;

    let tmp = std::env::temp_dir().join(format!("silex-stats-test-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&tmp)?;
    let _cleanup = TempDirGuard(tmp.clone());

    let mgr = ResourceManager::open(StorageLayout::new(tmp.join("store")))?;
    let empty_stats = mgr.storage_stats()?;
    assert_eq!(empty_stats.total_blobs, 0);
    assert_eq!(empty_stats.total_bytes, 0);
    assert_eq!(empty_stats.referenced_blobs, 0);
    assert_eq!(empty_stats.orphan_blobs, 0);
    assert_eq!(empty_stats.orphan_bytes, 0);

    let inst = mgr
        .instances()
        .create(CreateInstanceRequest::new("StatsDemo", "1.21.4"))?;
    let linked_bytes = build_zip(&[("fabric.mod.json", br#"{"id":"linked","name":"Linked"}"#)])?;
    let orphan_bytes = build_zip(&[("fabric.mod.json", br#"{"id":"orphan","name":"Orphan"}"#)])?;

    let linked_path = tmp.join("linked.jar");
    let orphan_path = tmp.join("orphan.jar");
    std::fs::write(&linked_path, &linked_bytes)?;
    std::fs::write(&orphan_path, &orphan_bytes)?;

    let (linked_blob, _) = mgr.ingest_file(&linked_path, Some(ResourceKind::Mod))?;
    let (orphan_blob, _) = mgr.ingest_file(&orphan_path, Some(ResourceKind::Mod))?;
    let _ = mgr.install_from_blob(
        &inst.manifest.id,
        &linked_blob.hashes.sha256,
        "linked.jar",
        ResourceKind::Mod,
    )?;

    let before_gc = mgr.storage_stats()?;
    assert_eq!(before_gc.total_blobs, 2);
    assert_eq!(
        before_gc.total_bytes,
        linked_blob.hashes.size + orphan_blob.hashes.size
    );
    assert_eq!(before_gc.referenced_blobs, 1);
    assert_eq!(before_gc.orphan_blobs, 1);
    assert_eq!(before_gc.orphan_bytes, orphan_blob.hashes.size);

    let gc_report = mgr.collect_garbage()?;
    assert_eq!(gc_report.removed_blobs, 1);

    let after_gc = mgr.storage_stats()?;
    assert_eq!(after_gc.total_blobs, 1);
    assert_eq!(after_gc.total_bytes, linked_blob.hashes.size);
    assert_eq!(after_gc.referenced_blobs, 1);
    assert_eq!(after_gc.orphan_blobs, 0);
    assert_eq!(after_gc.orphan_bytes, 0);
    Ok(())
}

struct TempDirGuard(std::path::PathBuf);

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

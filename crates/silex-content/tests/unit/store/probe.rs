//! 外部游戏目录只读探测（PCL / HMCL / MultiMC / Prism / Modrinth App / 标准 `.minecraft`）与全量迁入测试。

use std::fs;
use std::path::PathBuf;

use silex_core::instance::{LoaderKind, LoaderSpec};

use crate::store::{
    ExternalDirProbe, ExternalLayoutKind, ImportExternalRequest, ResourceManager,
    probe_external_directory,
};
use crate::test_common::{TempDirGuard, build_zip};

fn sample_mod_bytes(id: &str) -> Vec<u8> {
    let json = format!(r#"{{"schemaVersion":1,"id":"{id}","version":"1.0.0","name":"{id}"}}"#);
    build_zip(&[("fabric.mod.json", json.as_bytes())])
}

#[test]
fn probes_pcl_version_dir_with_fabric_libraries_and_custom_icon() {
    let guard = TempDirGuard::new("probe-pcl");
    let ver_dir = guard.path().join("1.21.1-Fabric");
    fs::create_dir_all(ver_dir.join("mods")).expect("mods");
    fs::create_dir_all(ver_dir.join("PCL")).expect("pcl");
    fs::write(
        ver_dir.join("PCL").join("Logo.png"),
        b"\x89PNG\r\n\x1a\n1234",
    )
    .expect("logo");

    let ver_json = r#"{
        "id": "1.21.1-Fabric",
        "inheritsFrom": "1.21.1",
        "mainClass": "net.fabricmc.loader.impl.launch.knot.KnotClient",
        "libraries": [
            { "name": "net.fabricmc:tiny-mappings-parser:0.3.0+build.17" },
            { "name": "net.fabricmc:fabric-loader:0.16.10" }
        ]
    }"#;
    fs::write(ver_dir.join("1.21.1-Fabric.json"), ver_json).expect("write json");

    let probe = probe_external_directory(&ver_dir).expect("probe pcl");
    let ExternalDirProbe::Single { layout, candidate } = probe else {
        panic!("expected Single, got {probe:?}");
    };
    assert_eq!(layout, ExternalLayoutKind::PclOrHmclVersionDir);
    assert_eq!(candidate.mc_version, "1.21.1");
    assert_eq!(
        candidate.loader,
        LoaderSpec::new(LoaderKind::Fabric, "0.16.10")
    );
    assert_eq!(candidate.suggested_name, "1.21.1-Fabric");
    assert_eq!(candidate.game_dir, ver_dir);
    assert_eq!(
        candidate.icon_path,
        Some(ver_dir.join("PCL").join("Logo.png"))
    );
}

#[test]
fn probes_hmcl_version_dir_with_patches_array() {
    let guard = TempDirGuard::new("probe-hmcl");
    let ver_dir = guard.path().join("HMCL-NeoForge");
    fs::create_dir_all(&ver_dir).expect("dir");

    let hmcl_json = r#"{
        "id": "HMCL-NeoForge",
        "patches": [
            { "id": "game", "version": "1.21.1" },
            { "id": "neoforge", "version": "21.1.72" }
        ]
    }"#;
    fs::write(ver_dir.join("HMCL-NeoForge.json"), hmcl_json).expect("write hmcl json");

    let probe = probe_external_directory(&ver_dir).expect("probe hmcl");
    let ExternalDirProbe::Single { layout, candidate } = probe else {
        panic!("expected Single, got {probe:?}");
    };
    assert_eq!(layout, ExternalLayoutKind::PclOrHmclVersionDir);
    assert_eq!(candidate.mc_version, "1.21.1");
    assert_eq!(
        candidate.loader,
        LoaderSpec::new(LoaderKind::NeoForge, "21.1.72")
    );
    assert_eq!(candidate.game_dir, ver_dir);
}

#[test]
fn probes_multimc_and_prism_instance_directory() {
    let guard = TempDirGuard::new("probe-prism");
    let inst_dir = guard.path().join("PrismPack");
    let mc_dir = inst_dir.join("minecraft");
    fs::create_dir_all(mc_dir.join("mods")).expect("mc mods");
    fs::write(inst_dir.join("custom_logo.png"), b"\x89PNG\r\n\x1a\nabcd").expect("icon");

    let mmc_pack = r#"{
        "formatVersion": 1,
        "components": [
            { "uid": "net.minecraft", "version": "1.20.1" },
            { "uid": "net.minecraftforge", "version": "47.3.0" }
        ]
    }"#;
    fs::write(inst_dir.join("mmc-pack.json"), mmc_pack).expect("write mmc-pack");
    fs::write(
        inst_dir.join("instance.cfg"),
        "InstanceType=OneSix\nname=My Prism Pack\niconKey=custom_logo\n",
    )
    .expect("write instance.cfg");

    let probe = probe_external_directory(&inst_dir).expect("probe prism");
    let ExternalDirProbe::Single { layout, candidate } = probe else {
        panic!("expected Single, got {probe:?}");
    };
    assert_eq!(layout, ExternalLayoutKind::MultiMcOrPrism);
    assert_eq!(candidate.suggested_name, "My Prism Pack");
    assert_eq!(candidate.mc_version, "1.20.1");
    assert_eq!(
        candidate.loader,
        LoaderSpec::new(LoaderKind::Forge, "47.3.0")
    );
    assert_eq!(candidate.game_dir, mc_dir);
    assert_eq!(candidate.icon_path, Some(inst_dir.join("custom_logo.png")));
}

#[test]
fn probes_modrinth_app_profile_directory() {
    let guard = TempDirGuard::new("probe-modrinth");
    let inst_dir = guard.path().join("Fabulously Optimized");
    fs::create_dir_all(&inst_dir).expect("dir");
    fs::write(inst_dir.join("icon.webp"), b"RIFF\x10\x00\x00\x00WEBP1234").expect("icon");

    let profile_json = r#"{
        "name": "Fabulously Optimized 6",
        "game_version": "1.21.4",
        "loader": "fabric",
        "loader_version": "0.16.10",
        "icon_path": "icon.webp"
    }"#;
    fs::write(inst_dir.join("profile.json"), profile_json).expect("write profile");

    let probe = probe_external_directory(&inst_dir).expect("probe modrinth");
    let ExternalDirProbe::Single { layout, candidate } = probe else {
        panic!("expected Single, got {probe:?}");
    };
    assert_eq!(layout, ExternalLayoutKind::ModrinthApp);
    assert_eq!(candidate.suggested_name, "Fabulously Optimized 6");
    assert_eq!(candidate.mc_version, "1.21.4");
    assert_eq!(
        candidate.loader,
        LoaderSpec::new(LoaderKind::Fabric, "0.16.10")
    );
    assert_eq!(candidate.game_dir, inst_dir);
    assert_eq!(candidate.icon_path, Some(inst_dir.join("icon.webp")));
}

#[test]
fn probes_standard_minecraft_single_and_multiple_versions_with_isolation_detection() {
    // 1. 单版本标准 .minecraft
    let single_guard = TempDirGuard::new("probe-std-single");
    let single_root = single_guard.path().join(".minecraft");
    let v1_dir = single_root.join("versions").join("1.21.4");
    fs::create_dir_all(&v1_dir).expect("v1 dir");
    fs::write(
        v1_dir.join("1.21.4.json"),
        r#"{"id":"1.21.4","mainClass":"net.minecraft.client.main.Main","libraries":[]}"#,
    )
    .expect("v1 json");

    let probe_single = probe_external_directory(&single_root).expect("probe single");
    let ExternalDirProbe::Single { layout, candidate } = probe_single else {
        panic!("expected Single, got {probe_single:?}");
    };
    assert_eq!(layout, ExternalLayoutKind::StandardMinecraft);
    assert_eq!(candidate.mc_version, "1.21.4");
    assert_eq!(candidate.loader, LoaderSpec::vanilla());
    assert_eq!(candidate.game_dir, single_root);

    // 2. 多版本标准 .minecraft（一个隔离，一个非隔离）
    let multi_guard = TempDirGuard::new("probe-std-multi");
    let multi_root = multi_guard.path().join(".minecraft");
    let isolated_dir = multi_root.join("versions").join("1.20.1-Forge");
    let shared_dir = multi_root.join("versions").join("1.21.4-Vanilla");
    fs::create_dir_all(isolated_dir.join("mods")).expect("isolated mods");
    fs::create_dir_all(&shared_dir).expect("shared dir");

    fs::write(
        isolated_dir.join("1.20.1-Forge.json"),
        r#"{
            "id": "1.20.1-Forge",
            "inheritsFrom": "1.20.1",
            "libraries": [
                { "name": "net.minecraftforge:forge:1.20.1-47.3.0" }
            ]
        }"#,
    )
    .expect("isolated json");
    fs::write(
        shared_dir.join("1.21.4-Vanilla.json"),
        r#"{"id":"1.21.4","mainClass":"net.minecraft.client.main.Main","libraries":[]}"#,
    )
    .expect("shared json");

    let probe_multi = probe_external_directory(&multi_root).expect("probe multi");
    let ExternalDirProbe::MultipleVersions { layout, candidates } = probe_multi else {
        panic!("expected MultipleVersions, got {probe_multi:?}");
    };
    assert_eq!(layout, ExternalLayoutKind::StandardMinecraft);
    assert_eq!(candidates.len(), 2);

    assert_eq!(candidates[0].id, "1.20.1-Forge");
    assert_eq!(candidates[0].mc_version, "1.20.1");
    assert_eq!(
        candidates[0].loader,
        LoaderSpec::new(LoaderKind::Forge, "47.3.0")
    );
    assert_eq!(candidates[0].game_dir, isolated_dir);

    assert_eq!(candidates[1].id, "1.21.4-Vanilla");
    assert_eq!(candidates[1].mc_version, "1.21.4");
    assert_eq!(candidates[1].loader, LoaderSpec::vanilla());
    assert_eq!(candidates[1].game_dir, multi_root);
}

#[test]
fn returns_unrecognized_for_invalid_or_empty_directories() {
    let empty = TempDirGuard::new("probe-empty");
    assert_eq!(
        probe_external_directory(empty.path()).expect("probe empty"),
        ExternalDirProbe::Unrecognized
    );

    // 含普通非 MC JSON 不应误判
    let random_json = TempDirGuard::new("probe-random-json");
    fs::write(
        random_json.path().join("package.json"),
        r#"{"name":"demo","version":"1.0.0"}"#,
    )
    .expect("write package.json");
    assert_eq!(
        probe_external_directory(random_json.path()).expect("probe random"),
        ExternalDirProbe::Unrecognized
    );

    // 空 versions/ 目录应返回 Unrecognized
    let empty_versions = TempDirGuard::new("probe-empty-versions");
    fs::create_dir_all(empty_versions.path().join("versions")).expect("versions");
    assert_eq!(
        probe_external_directory(empty_versions.path()).expect("probe empty versions"),
        ExternalDirProbe::Unrecognized
    );
}

#[test]
fn import_external_copies_custom_icon_preserves_disabled_mods_and_skips_version_jar() {
    let store_root = TempDirGuard::new("import-icon-store");
    let src_guard = TempDirGuard::new("import-icon-src");
    let src_dir = src_guard.path().join("MyPack");
    fs::create_dir_all(src_dir.join("mods")).expect("mods");
    fs::create_dir_all(src_dir.join("saves").join("world_a")).expect("saves");
    fs::create_dir_all(src_dir.join("logs")).expect("logs");

    fs::write(src_dir.join("MyPack.json"), r#"{"id":"1.21.1"}"#).expect("ver json");
    fs::write(src_dir.join("MyPack.jar"), b"fake-client-jar").expect("ver jar");
    fs::write(src_dir.join("icon.png"), b"\x89PNG\r\n\x1a\nicon-bytes").expect("icon");
    fs::write(src_dir.join("options.txt"), "fov:90\n").expect("options");
    fs::write(src_dir.join("logs").join("latest.log"), "skip me").expect("log");
    fs::write(
        src_dir.join("saves").join("world_a").join("level.dat"),
        b"world-data",
    )
    .expect("save");
    fs::write(
        src_dir.join("mods").join("sodium.jar.disabled"),
        sample_mod_bytes("sodium"),
    )
    .expect("disabled mod");

    let mgr = ResourceManager::from_root(store_root.path()).expect("open mgr");
    let req = ImportExternalRequest::new(&src_dir, "Migrated Pack", "1.21.1")
        .with_loader(LoaderSpec::new(LoaderKind::Fabric, "0.16.10"))
        .with_icon_path(Some(src_dir.join("icon.png")))
        .with_detected_layout(ExternalLayoutKind::PclOrHmclVersionDir);

    let report = mgr.import_external_instance(req).expect("import");
    assert_eq!(
        report.detected_layout,
        ExternalLayoutKind::PclOrHmclVersionDir
    );
    assert_eq!(
        report.instance.manifest.icon_path,
        Some(PathBuf::from("icon.png"))
    );
    assert!(report.instance.instance_dir.join("icon.png").is_file());
    assert!(report.instance.instance_dir.join("options.txt").is_file());
    assert!(
        report
            .instance
            .instance_dir
            .join("saves")
            .join("world_a")
            .join("level.dat")
            .is_file()
    );
    // 版本清单与客户端 jar 以及日志目录不应被拷贝进实例
    assert!(!report.instance.instance_dir.join("MyPack.json").exists());
    assert!(!report.instance.instance_dir.join("MyPack.jar").exists());
    assert!(
        !report
            .instance
            .instance_dir
            .join("logs")
            .join("latest.log")
            .exists()
    );

    // 验证 .disabled 状态被保留并正确索引
    let refs = mgr
        .list_instance_resources(&report.instance.manifest.id, None)
        .expect("list refs");
    assert_eq!(refs.len(), 1);
    assert_eq!(refs[0].reference.relative_path, "mods/sodium.jar.disabled");
    assert!(!refs[0].reference.enabled);
}

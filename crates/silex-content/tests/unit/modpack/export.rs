//! `.mrpack` 整合包瘦身导出与往返闭环集成测试。

use std::fs::{self, File};
use std::time::Duration;

use crate::modpack::{
    ExportFormat, ExportIncludeOptions, MrpackExportOptions, MrpackImportOptions,
    SILEX_PACK_MANIFEST_FILE_NAME, export_mrpack, import_mrpack,
};
use crate::modrinth::{ModrinthClient, ModrinthClientConfig};
use crate::store::{ResourceManager, compute_hashes_from_bytes};
use silex_core::instance::{CreateInstanceRequest, LoaderKind, LoaderSpec};
use silex_core::net::{HttpClientOptions, build_http_client};
use tokio_util::sync::CancellationToken;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};
use zip::ZipArchive;

use crate::test_common::TempDirGuard;

#[tokio::test]
async fn export_then_import_roundtrip_slims_modrinth_and_restores_all_files() {
    let server = MockServer::start().await;
    let src_root = TempDirGuard::new("mrpack-src");
    let dst_root = TempDirGuard::new("mrpack-dst");
    let src_mgr = ResourceManager::from_root(src_root.path()).unwrap();
    let dst_mgr = ResourceManager::from_root(dst_root.path()).unwrap();

    let inst = src_mgr
        .instances()
        .create(
            CreateInstanceRequest::new("MyPack", "1.20.1")
                .with_loader(LoaderSpec::new(LoaderKind::Fabric, "0.15.11")),
        )
        .unwrap();

    let remote_mod = b"remote-sodium-bytes";
    let local_mod = b"private-local-mod-bytes";
    fs::write(inst.mods_dir().join("sodium.jar"), remote_mod).unwrap();
    fs::write(inst.mods_dir().join("private.jar"), local_mod).unwrap();
    fs::write(inst.config_dir().join("test.toml"), b"fps = 120\n").unwrap();
    fs::write(inst.instance_dir.join("options.txt"), b"lang:zh_cn\n").unwrap();

    let remote_hashes = compute_hashes_from_bytes(remote_mod);
    Mock::given(method("POST"))
        .and(path("/version_files"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            remote_hashes.sha512.clone(): {
                "id": "ver-sodium",
                "project_id": "proj-sodium",
                "name": "Sodium",
                "version_number": "0.5.0",
                "files": [{
                    "hashes": { "sha512": remote_hashes.sha512, "sha1": remote_hashes.sha1 },
                    "url": format!("{}/dl/sodium.jar", server.uri()),
                    "filename": "sodium.jar",
                    "primary": true,
                    "size": remote_hashes.size
                }]
            }
        })))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/dl/sodium.jar"))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(remote_mod.as_slice()))
        .mount(&server)
        .await;

    let http = build_http_client(&HttpClientOptions::default()).unwrap();
    let mr_client = ModrinthClient::with_config(
        http.clone(),
        ModrinthClientConfig {
            base_url: server.uri(),
            max_retries: 1,
            initial_backoff: Duration::from_millis(5),
            max_backoff: Duration::from_millis(20),
            max_response_bytes: 1024 * 1024,
            ..ModrinthClientConfig::default()
        },
    );

    let pack_path = src_root.path().join("exported.mrpack");
    let export_report = export_mrpack(
        &inst.manifest.id,
        &pack_path,
        &src_mgr,
        Some(&mr_client),
        &MrpackExportOptions {
            format: ExportFormat::Mrpack,
            pack_name: Some("ExportedPack".to_owned()),
            pack_version: "1.2.0".to_owned(),
            summary: Some("roundtrip".to_owned()),
            include: ExportIncludeOptions::default(),
            resolve_modrinth_online: true,
            launcher_executable: None,
        },
        CancellationToken::new(),
    )
    .await
    .unwrap();

    assert_eq!(export_report.remote_file_count, 1);
    assert_eq!(export_report.override_file_count, 3);

    let mut zip = ZipArchive::new(File::open(&pack_path).unwrap()).unwrap();
    assert!(zip.by_name("overrides/mods/private.jar").is_ok());
    assert!(zip.by_name("overrides/mods/sodium.jar").is_err());

    let import_report = import_mrpack(
        &pack_path,
        &dst_mgr,
        &http,
        &MrpackImportOptions {
            install_game_and_loader: false,
            ..MrpackImportOptions::default()
        },
        CancellationToken::new(),
    )
    .await
    .unwrap();

    assert_eq!(import_report.downloaded_files, 1);
    assert_eq!(import_report.extracted_override_files, 3);
    assert_eq!(import_report.loader.kind, LoaderKind::Fabric);
    assert_eq!(import_report.loader.version.as_deref(), Some("0.15.11"));

    let imported_dir = &import_report.instance.instance_dir;
    assert_eq!(
        fs::read(imported_dir.join("mods/sodium.jar")).unwrap(),
        remote_mod
    );
    assert_eq!(
        fs::read(imported_dir.join("mods/private.jar")).unwrap(),
        local_mod
    );
    assert_eq!(
        fs::read(imported_dir.join("config/test.toml")).unwrap(),
        b"fps = 120\n"
    );
    assert_eq!(
        fs::read(imported_dir.join("options.txt")).unwrap(),
        b"lang:zh_cn\n"
    );
    assert_eq!(
        dst_mgr
            .list_instance_resources(&import_report.instance.manifest.id, None)
            .unwrap()
            .len(),
        2
    );
}

#[tokio::test]
async fn export_silex_zip_bundles_launcher_tacz_and_roundtrips() {
    let src_root = TempDirGuard::new("silex-pack-src");
    let dst_root = TempDirGuard::new("silex-pack-dst");
    let src_mgr = ResourceManager::from_root(src_root.path()).unwrap();
    let dst_mgr = ResourceManager::from_root(dst_root.path()).unwrap();

    let inst = src_mgr
        .instances()
        .create(
            CreateInstanceRequest::new("TaczPack", "1.20.1")
                .with_loader(LoaderSpec::new(LoaderKind::Forge, "47.3.0")),
        )
        .unwrap();

    let mod_bytes = b"tacz-mod-jar-bytes";
    let gun_zip_bytes = b"fake-tacz-gun-pack-zip";
    let gun_json_bytes = br#"{"name":"demo-pack"}"#;
    let servers_bytes = b"fake-servers-dat";
    let fake_exe_bytes = b"MZ-fake-silex-launcher-binary";

    fs::write(inst.mods_dir().join("tacz.jar"), mod_bytes).unwrap();
    fs::create_dir_all(inst.instance_dir.join("tacz/custom_pack")).unwrap();
    fs::write(
        inst.instance_dir.join("tacz/demo_gunpack.zip"),
        gun_zip_bytes,
    )
    .unwrap();
    fs::write(
        inst.instance_dir.join("tacz/custom_pack/pack.json"),
        gun_json_bytes,
    )
    .unwrap();
    fs::create_dir_all(inst.instance_dir.join("saves/empty_dir")).unwrap();
    let probe_before = crate::modpack::probe_export_content(&inst.instance_dir);
    assert_eq!(probe_before.tacz_pack_count, 2);
    assert_eq!(probe_before.saves_count, 0);
    assert!(!probe_before.has_servers_dat);

    fs::write(inst.instance_dir.join("servers.dat"), servers_bytes).unwrap();
    fs::create_dir_all(inst.instance_dir.join("saves/world1")).unwrap();
    fs::write(inst.instance_dir.join("saves/world1/level.dat"), b"nbt").unwrap();
    let probe_after = crate::modpack::probe_export_content(&inst.instance_dir);
    assert_eq!(probe_after.saves_count, 1);
    assert!(probe_after.has_servers_dat);

    let fake_exe_path = src_root.path().join("SilexLauncher.exe");
    fs::write(&fake_exe_path, fake_exe_bytes).unwrap();

    let silex_zip_path = src_root.path().join("tacz-pack-1.0.0.zip");
    let include = ExportIncludeOptions {
        include_servers: true,
        include_tacz: true,
        ..ExportIncludeOptions::default()
    };
    let report = export_mrpack(
        &inst.manifest.id,
        &silex_zip_path,
        &src_mgr,
        None,
        &MrpackExportOptions {
            format: ExportFormat::SilexZip,
            pack_name: Some("TaczPack".to_owned()),
            pack_version: "1.0.0".to_owned(),
            summary: Some("with launcher and tacz".to_owned()),
            include,
            resolve_modrinth_online: false,
            launcher_executable: Some(fake_exe_path.clone()),
        },
        CancellationToken::new(),
    )
    .await
    .unwrap();

    assert!(report.bundled_launcher);
    assert_eq!(report.remote_file_count, 0);
    assert_eq!(report.override_file_count, 4);

    {
        let mut zip = ZipArchive::new(File::open(&silex_zip_path).unwrap()).unwrap();
        assert!(zip.by_name("modrinth.index.json").is_ok());

        let mut manifest_entry = zip.by_name(SILEX_PACK_MANIFEST_FILE_NAME).unwrap();
        let mut manifest_raw = String::new();
        std::io::Read::read_to_string(&mut manifest_entry, &mut manifest_raw).unwrap();
        let manifest_json: serde_json::Value = serde_json::from_str(&manifest_raw).unwrap();
        assert_eq!(manifest_json["bundledLauncher"], "SilexLauncher.exe");
        assert_eq!(manifest_json["includesTacz"], true);
        drop(manifest_entry);

        let mut exe_entry = zip.by_name("SilexLauncher.exe").unwrap();
        let mut exe_out = Vec::new();
        std::io::Read::read_to_end(&mut exe_entry, &mut exe_out).unwrap();
        assert_eq!(exe_out, fake_exe_bytes);
        drop(exe_entry);

        assert!(zip.by_name("overrides/servers.dat").is_ok());
        assert!(zip.by_name("overrides/tacz/demo_gunpack.zip").is_ok());
        assert!(zip.by_name("overrides/tacz/custom_pack/pack.json").is_ok());
    }

    let http = build_http_client(&HttpClientOptions::default()).unwrap();
    let import_report = import_mrpack(
        &silex_zip_path,
        &dst_mgr,
        &http,
        &MrpackImportOptions {
            install_game_and_loader: false,
            ..MrpackImportOptions::default()
        },
        CancellationToken::new(),
    )
    .await
    .unwrap();
    let imported_dir = &import_report.instance.instance_dir;
    assert_eq!(
        fs::read(imported_dir.join("servers.dat")).unwrap(),
        servers_bytes
    );
    assert_eq!(
        fs::read(imported_dir.join("tacz/demo_gunpack.zip")).unwrap(),
        gun_zip_bytes
    );
    assert_eq!(
        fs::read(imported_dir.join("tacz/custom_pack/pack.json")).unwrap(),
        gun_json_bytes
    );
    assert!(!imported_dir.join("SilexLauncher.exe").exists());

    // 标准 .mrpack 模式不打包启动器本体，未勾选服务器与 TaCZ 时不打包对应文件
    let mrpack_path = src_root.path().join("plain.mrpack");
    let mrpack_report = export_mrpack(
        &inst.manifest.id,
        &mrpack_path,
        &src_mgr,
        None,
        &MrpackExportOptions {
            format: ExportFormat::Mrpack,
            pack_name: Some("PlainPack".to_owned()),
            pack_version: "1.0.0".to_owned(),
            summary: None,
            include: ExportIncludeOptions::default(),
            resolve_modrinth_online: false,
            launcher_executable: Some(fake_exe_path),
        },
        CancellationToken::new(),
    )
    .await
    .unwrap();
    assert!(!mrpack_report.bundled_launcher);

    let mut mr_zip = ZipArchive::new(File::open(&mrpack_path).unwrap()).unwrap();
    assert!(mr_zip.by_name(SILEX_PACK_MANIFEST_FILE_NAME).is_err());
    assert!(mr_zip.by_name("SilexLauncher.exe").is_err());
    assert!(mr_zip.by_name("overrides/servers.dat").is_err());
    assert!(mr_zip.by_name("overrides/tacz/demo_gunpack.zip").is_err());
}

//! `.mrpack` 整合包瘦身导出与往返闭环集成测试。

use std::fs::{self, File};
use std::time::Duration;

use silex_content::modpack::{
    ExportIncludeOptions, MrpackExportOptions, MrpackImportOptions, export_mrpack, import_mrpack,
};
use silex_content::modrinth::{ModrinthClient, ModrinthClientConfig};
use silex_content::store::{ResourceManager, compute_hashes_from_bytes};
use silex_core::instance::{CreateInstanceRequest, LoaderKind, LoaderSpec};
use silex_core::net::{HttpClientOptions, build_http_client};
use tokio_util::sync::CancellationToken;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};
use zip::ZipArchive;

use crate::integration::common::TempDirGuard;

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
            pack_name: Some("ExportedPack".to_owned()),
            pack_version: "1.2.0".to_owned(),
            summary: Some("roundtrip".to_owned()),
            include: ExportIncludeOptions::default(),
            resolve_modrinth_online: true,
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

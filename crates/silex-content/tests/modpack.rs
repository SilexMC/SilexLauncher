//! `.mrpack` 整合包导入导出往返闭环与安全边界集成测试。

#![allow(clippy::expect_used, clippy::unwrap_used)]

use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use silex_content::error::ContentError;
use silex_content::modpack::{
    ExportIncludeOptions, MRPACK_INDEX_FILE_NAME, MrpackEnvSupport, MrpackExportOptions,
    MrpackFile, MrpackFileEnv, MrpackHashes, MrpackImportOptions, MrpackIndex, export_mrpack,
    import_mrpack, read_mrpack_index,
};
use silex_content::modrinth::{ModrinthClient, ModrinthClientConfig};
use silex_content::store::{ResourceManager, compute_hashes_from_bytes, set_readonly};
use silex_core::instance::{CreateInstanceRequest, LoaderKind, LoaderSpec};
use silex_core::minecraft::InstallOptions;
use silex_core::net::{HttpClientOptions, MirrorProvider, ResourceKind, build_http_client};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};
use zip::write::SimpleFileOptions;
use zip::{ZipArchive, ZipWriter};

struct TempRoot {
    path: PathBuf,
}

impl TempRoot {
    fn new(label: &str) -> Self {
        let path = std::env::temp_dir().join(format!("silex-mrpack-{label}-{}", Uuid::new_v4()));
        fs::create_dir_all(&path).unwrap();
        Self { path }
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempRoot {
    fn drop(&mut self) {
        let _ = clear_readonly(&self.path);
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn clear_readonly(dir: &Path) -> std::io::Result<()> {
    if !dir.is_dir() {
        return Ok(());
    }
    for entry in fs::read_dir(dir)? {
        let p = entry?.path();
        if p.is_dir() {
            clear_readonly(&p)?;
        } else {
            let _ = set_readonly(&p, false);
        }
    }
    Ok(())
}

fn write_zip(dest: &Path, entries: &[(&str, &[u8])]) {
    let file = File::create(dest).unwrap();
    let mut zip = ZipWriter::new(file);
    let opts = SimpleFileOptions::default();
    for (name, data) in entries {
        zip.start_file(*name, opts).unwrap();
        zip.write_all(data).unwrap();
    }
    zip.finish().unwrap();
}

struct MockMirror {
    base_url: String,
}

impl MirrorProvider for MockMirror {
    fn resolve_candidates(
        &self,
        _kind: ResourceKind,
        official_url: &str,
    ) -> silex_core::Result<Vec<String>> {
        if let Some(rest) = official_url.strip_prefix("https://meta.fabricmc.net/") {
            Ok(vec![format!("{}/fabric-meta/{rest}", self.base_url)])
        } else {
            Ok(vec![official_url.to_owned()])
        }
    }
}

#[tokio::test]
async fn export_then_import_roundtrip_slims_modrinth_and_restores_all_files() {
    let server = MockServer::start().await;
    let src_root = TempRoot::new("src");
    let dst_root = TempRoot::new("dst");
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
    assert_eq!(export_report.override_file_count, 3); // private.jar + config/test.toml + options.txt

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
async fn rejects_zip_slip_and_zip_bomb() {
    let temp = TempRoot::new("sec");
    let mgr = ResourceManager::from_root(temp.path()).unwrap();
    let http = build_http_client(&HttpClientOptions::default()).unwrap();

    // 1. files[].path 路径穿越
    let bad_index = MrpackIndex {
        format_version: 1,
        game: "minecraft".to_owned(),
        version_id: "1.0.0".to_owned(),
        name: "Evil".to_owned(),
        summary: None,
        files: vec![MrpackFile {
            path: "../evil.jar".to_owned(),
            hashes: MrpackHashes::default(),
            env: None,
            downloads: vec![],
            file_size: 0,
        }],
        dependencies: BTreeMap::from([("minecraft".to_owned(), "1.20.1".to_owned())]),
    };
    let bad_pack = temp.path().join("bad-index.mrpack");
    write_zip(
        &bad_pack,
        &[(
            MRPACK_INDEX_FILE_NAME,
            &serde_json::to_vec(&bad_index).unwrap(),
        )],
    );
    assert!(matches!(
        read_mrpack_index(&bad_pack),
        Err(ContentError::Modpack { .. })
    ));

    // 2. overrides 路径穿越
    let ok_index = MrpackIndex {
        files: vec![],
        ..bad_index
    };
    let slip_pack = temp.path().join("slip.mrpack");
    write_zip(
        &slip_pack,
        &[
            (
                MRPACK_INDEX_FILE_NAME,
                &serde_json::to_vec(&ok_index).unwrap(),
            ),
            ("overrides/../../evil.txt", b"boom"),
        ],
    );
    let err = import_mrpack(
        &slip_pack,
        &mgr,
        &http,
        &MrpackImportOptions {
            install_game_and_loader: false,
            ..MrpackImportOptions::default()
        },
        CancellationToken::new(),
    )
    .await
    .unwrap_err();
    assert!(matches!(err, ContentError::Modpack { .. }));

    // 3. Zip Bomb 超出累计解压预算
    let bomb_pack = temp.path().join("bomb.mrpack");
    write_zip(
        &bomb_pack,
        &[
            (
                MRPACK_INDEX_FILE_NAME,
                &serde_json::to_vec(&ok_index).unwrap(),
            ),
            ("overrides/config/big.bin", &vec![b'x'; 2048]),
        ],
    );
    let err = import_mrpack(
        &bomb_pack,
        &mgr,
        &http,
        &MrpackImportOptions {
            install_game_and_loader: false,
            max_override_bytes: 512,
            ..MrpackImportOptions::default()
        },
        CancellationToken::new(),
    )
    .await
    .unwrap_err();
    assert!(matches!(err, ContentError::Modpack { .. }));
}

#[tokio::test]
async fn handles_server_skip_client_override_url_fallback_and_hash_mismatch() {
    let server = MockServer::start().await;
    let temp = TempRoot::new("fallback");
    let mgr = ResourceManager::from_root(temp.path()).unwrap();
    let http = build_http_client(&HttpClientOptions::default()).unwrap();

    let mod_bytes = b"fallback-mod-ok";
    let h = compute_hashes_from_bytes(mod_bytes);

    Mock::given(method("GET"))
        .and(path("/bad-mirror/mod.jar"))
        .respond_with(ResponseTemplate::new(500))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/good-mirror/mod.jar"))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(mod_bytes.as_slice()))
        .mount(&server)
        .await;

    let index = MrpackIndex {
        format_version: 1,
        game: "minecraft".to_owned(),
        version_id: "1.0.0".to_owned(),
        name: "FallbackPack".to_owned(),
        summary: None,
        files: vec![
            MrpackFile {
                path: "mods/server-only.jar".to_owned(),
                hashes: MrpackHashes::default(),
                env: Some(MrpackFileEnv {
                    client: MrpackEnvSupport::Unsupported,
                    server: MrpackEnvSupport::Required,
                }),
                downloads: vec![format!("{}/should-not-hit", server.uri())],
                file_size: 10,
            },
            MrpackFile {
                path: "mods/fallback.jar".to_owned(),
                hashes: MrpackHashes {
                    sha1: h.sha1,
                    sha512: h.sha512,
                },
                env: None,
                downloads: vec![
                    format!("{}/bad-mirror/mod.jar", server.uri()),
                    format!("{}/good-mirror/mod.jar", server.uri()),
                ],
                file_size: h.size,
            },
        ],
        dependencies: BTreeMap::from([("minecraft".to_owned(), "1.20.1".to_owned())]),
    };

    let pack_path = temp.path().join("fallback.mrpack");
    write_zip(
        &pack_path,
        &[
            (MRPACK_INDEX_FILE_NAME, &serde_json::to_vec(&index).unwrap()),
            ("overrides/config/a.txt", b"base"),
            ("client-overrides/config/a.txt", b"client-wins"),
        ],
    );

    let report = import_mrpack(
        &pack_path,
        &mgr,
        &http,
        &MrpackImportOptions {
            install_game_and_loader: false,
            ..MrpackImportOptions::default()
        },
        CancellationToken::new(),
    )
    .await
    .unwrap();
    assert_eq!(report.skipped_server_only_files, 1);
    assert_eq!(report.downloaded_files, 1);
    let mut content = String::new();
    File::open(report.instance.instance_dir.join("config/a.txt"))
        .unwrap()
        .read_to_string(&mut content)
        .unwrap();
    assert_eq!(content, "client-wins");

    // 校验 sha512 不匹配被拒绝
    let bad_hash_index = MrpackIndex {
        files: vec![MrpackFile {
            path: "mods/bad.jar".to_owned(),
            hashes: MrpackHashes {
                sha1: String::new(),
                sha512: "0".repeat(128),
            },
            env: None,
            downloads: vec![format!("{}/good-mirror/mod.jar", server.uri())],
            file_size: h.size,
        }],
        ..index
    };
    let bad_hash_pack = temp.path().join("bad-hash.mrpack");
    write_zip(
        &bad_hash_pack,
        &[(
            MRPACK_INDEX_FILE_NAME,
            &serde_json::to_vec(&bad_hash_index).unwrap(),
        )],
    );
    let err = import_mrpack(
        &bad_hash_pack,
        &mgr,
        &http,
        &MrpackImportOptions {
            install_game_and_loader: false,
            ..MrpackImportOptions::default()
        },
        CancellationToken::new(),
    )
    .await
    .unwrap_err();
    assert!(matches!(
        err,
        ContentError::Core(silex_core::CoreError::HashMismatch { .. })
    ));
}

#[tokio::test]
async fn imports_mrpack_and_auto_installs_vanilla_and_fabric() {
    let server = MockServer::start().await;
    let temp = TempRoot::new("full");
    let mgr = ResourceManager::from_root(temp.path()).unwrap();
    let http = build_http_client(&HttpClientOptions::default()).unwrap();

    let version_json = serde_json::json!({
        "id": "1.20.1",
        "type": "release",
        "mainClass": "net.minecraft.client.main.Main",
        "libraries": []
    });
    let version_bytes = serde_json::to_vec(&version_json).unwrap();
    let version_sha1 = compute_hashes_from_bytes(&version_bytes).sha1;

    Mock::given(method("GET"))
        .and(path("/manifest.json"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "latest": { "release": "1.20.1", "snapshot": "1.20.1" },
            "versions": [{
                "id": "1.20.1",
                "type": "release",
                "url": format!("{}/version/1.20.1.json", server.uri()),
                "time": "2023-06-12T00:00:00+00:00",
                "releaseTime": "2023-06-12T00:00:00+00:00",
                "sha1": version_sha1,
                "complianceLevel": 1
            }]
        })))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/version/1.20.1.json"))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(version_bytes))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path(
            "/fabric-meta/v2/versions/loader/1.20.1/0.15.11/profile/json",
        ))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "id": "fabric-loader-0.15.11-1.20.1",
            "inheritsFrom": "1.20.1",
            "mainClass": "net.fabricmc.loader.impl.launch.knot.KnotClient",
            "libraries": []
        })))
        .mount(&server)
        .await;

    let index = MrpackIndex {
        format_version: 1,
        game: "minecraft".to_owned(),
        version_id: "1.0.0".to_owned(),
        name: "FabricAuto".to_owned(),
        summary: None,
        files: vec![],
        dependencies: BTreeMap::from([
            ("minecraft".to_owned(), "1.20.1".to_owned()),
            ("fabric-loader".to_owned(), "0.15.11".to_owned()),
        ]),
    };
    let pack_path = temp.path().join("fabric-auto.mrpack");
    write_zip(
        &pack_path,
        &[(MRPACK_INDEX_FILE_NAME, &serde_json::to_vec(&index).unwrap())],
    );

    let report = import_mrpack(
        &pack_path,
        &mgr,
        &http,
        &MrpackImportOptions {
            install_game_and_loader: true,
            vanilla_options: Some(
                InstallOptions::for_storage(mgr.layout().clone())
                    .with_manifest_url(format!("{}/manifest.json", server.uri()))
                    .with_auto_init_instance(false),
            ),
            mirror: Some(Arc::new(MockMirror {
                base_url: server.uri(),
            })),
            ..MrpackImportOptions::default()
        },
        CancellationToken::new(),
    )
    .await
    .unwrap();

    assert!(report.installed_game);
    assert!(report.installed_loader);
    assert_eq!(
        report.instance.manifest.loader.version_id.as_deref(),
        Some("fabric-loader-0.15.11-1.20.1")
    );
    assert!(
        mgr.layout()
            .shared_versions_dir()
            .join("fabric-loader-0.15.11-1.20.1/fabric-loader-0.15.11-1.20.1.json")
            .is_file()
    );
}

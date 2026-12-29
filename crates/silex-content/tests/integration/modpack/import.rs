//! `.mrpack` 整合包导入安全边界、回退校验与自动装原版/Fabric 集成测试。

use std::collections::BTreeMap;
use std::fs::File;
use std::io::Read;
use std::sync::Arc;

use silex_content::error::ContentError;
use silex_content::modpack::{
    MRPACK_INDEX_FILE_NAME, MrpackEnvSupport, MrpackFile, MrpackFileEnv, MrpackHashes,
    MrpackImportOptions, MrpackIndex, import_mrpack, read_mrpack_index,
};
use silex_content::store::{ResourceManager, compute_hashes_from_bytes};
use silex_core::minecraft::InstallOptions;
use silex_core::net::{HttpClientOptions, MirrorProvider, ResourceKind, build_http_client};
use tokio_util::sync::CancellationToken;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

use crate::integration::common::{TempDirGuard, write_zip_file};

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
async fn rejects_zip_slip_and_zip_bomb() {
    let temp = TempDirGuard::new("mrpack-sec");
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
    write_zip_file(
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
    write_zip_file(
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
    write_zip_file(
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
    let temp = TempDirGuard::new("mrpack-fallback");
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
    write_zip_file(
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
    write_zip_file(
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
    let temp = TempDirGuard::new("mrpack-full");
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
    write_zip_file(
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

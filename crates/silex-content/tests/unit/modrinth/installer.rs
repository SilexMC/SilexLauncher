//! Modrinth 安装器、传递前置依赖解析、循环检测、数据包与 CoW 更新测试。

use std::fs;

use crate::error::ContentError;
use crate::modrinth::{InstallTarget, ModrinthInstallOptions, ModrinthInstallReport};
use crate::store::{ResourceKind, compute_hashes_from_bytes};
use silex_core::CoreError;
use silex_core::instance::CreateInstanceRequest;
use tokio_util::sync::CancellationToken;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

use crate::test_common::{
    TempDirGuard, make_modrinth_installer, make_project_version, required_dep,
};

#[tokio::test]
async fn installs_transitive_and_diamond_dependencies() {
    let server = MockServer::start().await;
    let temp = TempDirGuard::new("mr-deps");
    let (installer, mgr) = make_modrinth_installer(&server.uri(), temp.path());
    let inst = mgr
        .instances()
        .create(CreateInstanceRequest::new("Test", "1.20.1"))
        .unwrap();

    let d_bytes = b"mod-d-content";
    let c_bytes = b"mod-c-content";
    let b_bytes = b"mod-b-content";
    let a_bytes = b"mod-a-content";

    let ver_d = make_project_version(
        "vd",
        "proj-d",
        "d.jar",
        format!("{}/dl/d.jar", server.uri()),
        d_bytes,
        vec![],
        "1.20.1",
    );
    let ver_c = make_project_version(
        "vc",
        "proj-c",
        "c.jar",
        format!("{}/dl/c.jar", server.uri()),
        c_bytes,
        vec![required_dep("proj-d", Some("vd"))],
        "1.20.1",
    );
    let ver_b = make_project_version(
        "vb",
        "proj-b",
        "b.jar",
        format!("{}/dl/b.jar", server.uri()),
        b_bytes,
        vec![
            required_dep("proj-c", None),
            required_dep("proj-d", Some("vd")),
        ],
        "1.20.1",
    );
    let ver_a = make_project_version(
        "va",
        "proj-a",
        "a.jar",
        format!("{}/dl/a.jar", server.uri()),
        a_bytes,
        vec![required_dep("proj-b", Some("vb"))],
        "1.20.1",
    );

    Mock::given(method("GET"))
        .and(path("/version/vb"))
        .respond_with(ResponseTemplate::new(200).set_body_json(&ver_b))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/project/proj-c/version"))
        .respond_with(ResponseTemplate::new(200).set_body_json(vec![&ver_c]))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/version/vd"))
        .respond_with(ResponseTemplate::new(200).set_body_json(&ver_d))
        .mount(&server)
        .await;

    for (name, bytes) in [
        ("a.jar", a_bytes.as_slice()),
        ("b.jar", b_bytes.as_slice()),
        ("c.jar", c_bytes.as_slice()),
        ("d.jar", d_bytes.as_slice()),
    ] {
        Mock::given(method("GET"))
            .and(path(format!("/dl/{name}")))
            .respond_with(ResponseTemplate::new(200).set_body_bytes(bytes))
            .expect(1)
            .mount(&server)
            .await;
    }

    let report = installer
        .install_version(
            &ver_a,
            &InstallTarget::InstanceDir {
                instance_id: inst.manifest.id.clone(),
                kind: ResourceKind::Mod,
            },
            &ModrinthInstallOptions {
                game_version: Some("1.20.1".to_owned()),
                loader: Some("fabric".to_owned()),
                ..ModrinthInstallOptions::default()
            },
            CancellationToken::new(),
        )
        .await
        .unwrap();

    assert_eq!(report.dependencies.len(), 3);
    assert_eq!(report.root.file_name, "a.jar");
    for name in ["a.jar", "b.jar", "c.jar", "d.jar"] {
        assert!(inst.mods_dir().join(name).is_file());
    }

    let indexed = mgr
        .index()
        .get_blob_by_sha256(&report.root.reference.blob_sha256)
        .unwrap()
        .unwrap();
    assert_eq!(indexed.modrinth_project_id.as_deref(), Some("proj-a"));
    assert_eq!(indexed.modrinth_version_id.as_deref(), Some("va"));
}

#[tokio::test]
async fn circular_dependency_is_rejected() {
    let server = MockServer::start().await;
    let temp = TempDirGuard::new("mr-cycle");
    let (installer, mgr) = make_modrinth_installer(&server.uri(), temp.path());
    let inst = mgr
        .instances()
        .create(CreateInstanceRequest::new("Cycle", "1.20.1"))
        .unwrap();

    let ver_b = make_project_version(
        "vb",
        "proj-b",
        "b.jar",
        format!("{}/dl/b.jar", server.uri()),
        b"b",
        vec![required_dep("proj-a", Some("va"))],
        "1.20.1",
    );
    let ver_a = make_project_version(
        "va",
        "proj-a",
        "a.jar",
        format!("{}/dl/a.jar", server.uri()),
        b"a",
        vec![required_dep("proj-b", Some("vb"))],
        "1.20.1",
    );

    Mock::given(method("GET"))
        .and(path("/version/vb"))
        .respond_with(ResponseTemplate::new(200).set_body_json(&ver_b))
        .mount(&server)
        .await;

    let err = installer
        .install_version(
            &ver_a,
            &InstallTarget::InstanceDir {
                instance_id: inst.manifest.id.clone(),
                kind: ResourceKind::Mod,
            },
            &ModrinthInstallOptions::default(),
            CancellationToken::new(),
        )
        .await
        .unwrap_err();
    assert!(matches!(err, ContentError::DependencyResolution { .. }));
    assert!(!inst.mods_dir().join("a.jar").exists());
}

#[tokio::test]
async fn skips_existing_local_dependency_and_deduplicates_blob() {
    let server = MockServer::start().await;
    let temp = TempDirGuard::new("mr-dedup");
    let (installer, mgr) = make_modrinth_installer(&server.uri(), temp.path());
    let inst = mgr
        .instances()
        .create(CreateInstanceRequest::new("Dedup", "1.20.1"))
        .unwrap();

    let dep_bytes = b"existing-dep-jar";
    let main_bytes = b"main-mod-jar";
    let dep_ver = make_project_version(
        "vd",
        "proj-dep",
        "dep.jar",
        format!("{}/dl/dep.jar", server.uri()),
        dep_bytes,
        vec![],
        "1.20.1",
    );
    let main_ver = make_project_version(
        "vm",
        "proj-main",
        "main.jar",
        format!("{}/dl/main.jar", server.uri()),
        main_bytes,
        vec![required_dep("proj-dep", Some("vd"))],
        "1.20.1",
    );

    fs::write(inst.mods_dir().join("dep.jar"), dep_bytes).unwrap();
    mgr.sync_instance(&inst.manifest.id).unwrap();
    let pre_path = temp.path().join("pre-main.jar");
    fs::write(&pre_path, main_bytes).unwrap();
    mgr.ingest_file(&pre_path, Some(ResourceKind::Mod)).unwrap();

    let dep_sha512 = compute_hashes_from_bytes(dep_bytes).sha512;
    Mock::given(method("POST"))
        .and(path("/version_files"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            dep_sha512: dep_ver
        })))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/dl/main.jar"))
        .respond_with(ResponseTemplate::new(500))
        .expect(0)
        .mount(&server)
        .await;

    let report = installer
        .install_version(
            &main_ver,
            &InstallTarget::InstanceDir {
                instance_id: inst.manifest.id.clone(),
                kind: ResourceKind::Mod,
            },
            &ModrinthInstallOptions::default(),
            CancellationToken::new(),
        )
        .await
        .unwrap();

    assert!(report.root.deduplicated);
    assert!(report.dependencies.is_empty());
    assert_eq!(
        report.skipped_existing_projects,
        vec!["proj-dep".to_owned()]
    );
}

#[tokio::test]
async fn installs_datapack_to_world_and_cow_update_preserves_other_instance() {
    let server = MockServer::start().await;
    let temp = TempDirGuard::new("mr-cow");
    let (installer, mgr) = make_modrinth_installer(&server.uri(), temp.path());
    let inst1 = mgr
        .instances()
        .create(CreateInstanceRequest::new("Inst1", "1.20.1"))
        .unwrap();
    let inst2 = mgr
        .instances()
        .create(CreateInstanceRequest::new("Inst2", "1.20.1"))
        .unwrap();

    let dp_bytes = b"datapack-zip";
    let dp_ver = make_project_version(
        "dp1",
        "proj-dp",
        "cool-dp.zip",
        format!("{}/dl/cool-dp.zip", server.uri()),
        dp_bytes,
        vec![],
        "1.20.1",
    );
    Mock::given(method("GET"))
        .and(path("/dl/cool-dp.zip"))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(dp_bytes.as_slice()))
        .mount(&server)
        .await;

    let dp_report = installer
        .install_version(
            &dp_ver,
            &InstallTarget::WorldDataPack {
                instance_id: inst1.manifest.id.clone(),
                world_folder: "survival".to_owned(),
            },
            &ModrinthInstallOptions::default(),
            CancellationToken::new(),
        )
        .await
        .unwrap();
    assert_eq!(dp_report.reference_kind(), ResourceKind::DataPack);
    assert!(
        inst1
            .saves_dir()
            .join("survival/datapacks/cool-dp.zip")
            .is_file()
    );

    let old_bytes = b"old-mod-v1";
    let new_bytes = b"new-mod-v2-content";
    let old_ver = make_project_version(
        "v1",
        "proj-mod",
        "mymod-1.0.jar",
        format!("{}/dl/mymod-1.0.jar", server.uri()),
        old_bytes,
        vec![],
        "1.20.1",
    );
    let new_ver = make_project_version(
        "v2",
        "proj-mod",
        "mymod-2.0.jar",
        format!("{}/dl/mymod-2.0.jar", server.uri()),
        new_bytes,
        vec![],
        "1.20.1",
    );
    let old_sha512 = compute_hashes_from_bytes(old_bytes).sha512;

    Mock::given(method("GET"))
        .and(path("/dl/mymod-1.0.jar"))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(old_bytes.as_slice()))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/dl/mymod-2.0.jar"))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(new_bytes.as_slice()))
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/version_files/update"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            old_sha512: new_ver
        })))
        .mount(&server)
        .await;

    let r1 = installer
        .install_version(
            &old_ver,
            &InstallTarget::InstanceDir {
                instance_id: inst1.manifest.id.clone(),
                kind: ResourceKind::Mod,
            },
            &ModrinthInstallOptions::default(),
            CancellationToken::new(),
        )
        .await
        .unwrap();
    installer
        .install_version(
            &old_ver,
            &InstallTarget::InstanceDir {
                instance_id: inst2.manifest.id.clone(),
                kind: ResourceKind::Mod,
            },
            &ModrinthInstallOptions::default(),
            CancellationToken::new(),
        )
        .await
        .unwrap();
    mgr.set_resource_enabled(&inst1.manifest.id, "mods/mymod-1.0.jar", false)
        .unwrap();

    let candidates = installer
        .check_instance_updates(
            &inst1.manifest.id,
            Some(ResourceKind::Mod),
            "1.20.1",
            Some("fabric"),
            CancellationToken::new(),
        )
        .await
        .unwrap();

    assert_eq!(candidates.len(), 1);
    let updated_item = installer
        .apply_update(&candidates[0], CancellationToken::new())
        .await
        .unwrap();
    assert_eq!(
        updated_item.new_reference.relative_path,
        "mods/mymod-2.0.jar.disabled"
    );
    assert!(!updated_item.new_reference.enabled);
    assert_eq!(
        fs::read(inst1.mods_dir().join("mymod-2.0.jar.disabled")).unwrap(),
        new_bytes
    );
    assert!(!inst1.mods_dir().join("mymod-1.0.jar.disabled").exists());
    assert_eq!(
        fs::read(inst2.mods_dir().join("mymod-1.0.jar")).unwrap(),
        old_bytes
    );
    let old_blob_path = mgr
        .blobs()
        .get_path(&r1.root.reference.blob_sha256)
        .unwrap()
        .unwrap();
    assert!(
        fs::metadata(old_blob_path)
            .unwrap()
            .permissions()
            .readonly()
    );
}

#[tokio::test]
async fn tampered_download_returns_hash_mismatch_and_cleans_part() {
    let server = MockServer::start().await;
    let temp = TempDirGuard::new("mr-tampered");
    let (installer, mgr) = make_modrinth_installer(&server.uri(), temp.path());
    let ver = make_project_version(
        "vt",
        "proj-t",
        "t.jar",
        format!("{}/dl/t.jar", server.uri()),
        b"expected-bytes",
        vec![],
        "1.20.1",
    );

    Mock::given(method("GET"))
        .and(path("/dl/t.jar"))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(b"corrupted-bytes".as_slice()))
        .mount(&server)
        .await;

    let err = installer
        .download_file_to_blob(
            ver.primary_file().unwrap(),
            ResourceKind::Mod,
            None,
            CancellationToken::new(),
        )
        .await
        .unwrap_err();
    assert!(matches!(
        err,
        ContentError::Core(CoreError::HashMismatch { .. })
    ));

    let tmp_dir = mgr.blobs().blobs_dir().join(".tmp");
    let leftover = fs::read_dir(&tmp_dir).map(Iterator::count).unwrap_or(0);
    assert_eq!(leftover, 0);
}

trait ReportKindExt {
    fn reference_kind(&self) -> ResourceKind;
}

impl ReportKindExt for ModrinthInstallReport {
    fn reference_kind(&self) -> ResourceKind {
        self.root.reference.kind
    }
}

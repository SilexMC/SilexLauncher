//! Modrinth 安装器、传递前置依赖解析、循环检测、数据包与 CoW 更新测试。

use std::fs;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use crate::error::ContentError;
use crate::modrinth::{
    InstallTarget, ModrinthClient, ModrinthClientConfig, ModrinthInstallOptions,
    ModrinthInstallReport, ModrinthInstaller,
};
use crate::store::{ResourceKind, ResourceManager, compute_hashes_from_bytes};
use silex_core::CoreError;
use silex_core::instance::CreateInstanceRequest;
use silex_core::net::{
    HttpClientOptions, MirrorProvider, ResourceKind as NetResourceKind, build_http_client,
};
use tokio_util::sync::CancellationToken;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, Request, Respond, ResponseTemplate};

use crate::test_common::{
    TempDirGuard, build_zip, make_modrinth_installer, make_project_version, required_dep,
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
        ("vd", "proj-d"),
        "d.jar",
        format!("{}/dl/d.jar", server.uri()),
        d_bytes,
        vec![],
        "1.20.1",
    );
    let ver_c = make_project_version(
        ("vc", "proj-c"),
        "c.jar",
        format!("{}/dl/c.jar", server.uri()),
        c_bytes,
        vec![required_dep("proj-d", Some("vd"))],
        "1.20.1",
    );
    let ver_b = make_project_version(
        ("vb", "proj-b"),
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
        ("va", "proj-a"),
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
        ("vb", "proj-b"),
        "b.jar",
        format!("{}/dl/b.jar", server.uri()),
        b"b",
        vec![required_dep("proj-a", Some("va"))],
        "1.20.1",
    );
    let ver_a = make_project_version(
        ("va", "proj-a"),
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
        ("vd", "proj-dep"),
        "dep.jar",
        format!("{}/dl/dep.jar", server.uri()),
        dep_bytes,
        vec![],
        "1.20.1",
    );
    let main_ver = make_project_version(
        ("vm", "proj-main"),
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
        ("dp1", "proj-dp"),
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
        ("v1", "proj-mod"),
        "mymod-1.0.jar",
        format!("{}/dl/mymod-1.0.jar", server.uri()),
        old_bytes,
        vec![],
        "1.20.1",
    );
    let new_ver = make_project_version(
        ("v2", "proj-mod"),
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
        ("vt", "proj-t"),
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

#[tokio::test]
async fn concurrent_installs_sharing_dependency_keep_single_version() {
    let server = MockServer::start().await;
    let temp = TempDirGuard::new("mr-concurrent-dep");
    let (installer_a, mgr) = make_modrinth_installer(&server.uri(), temp.path());
    let (installer_b, _) = make_modrinth_installer(&server.uri(), temp.path());
    let inst = mgr
        .instances()
        .create(CreateInstanceRequest::new("Concurrent", "1.21.1"))
        .unwrap();

    let cloth_128_bytes = build_zip(&[(
        "fabric.mod.json",
        br#"{"schemaVersion":1,"id":"cloth-config","version":"15.0.128","name":"Cloth Config"}"#,
    )]);
    let cloth_130_bytes = build_zip(&[(
        "fabric.mod.json",
        br#"{"schemaVersion":1,"id":"cloth-config","version":"15.0.130","name":"Cloth Config"}"#,
    )]);
    let mod_a_bytes = b"mod-a-payload";
    let mod_b_bytes = b"mod-b-payload";

    let ver_cloth_128 = make_project_version(
        ("vc-128", "proj-cloth"),
        "cloth-config-15.0.128-fabric.jar",
        format!("{}/dl/cloth-config-15.0.128-fabric.jar", server.uri()),
        &cloth_128_bytes,
        vec![],
        "1.21.1",
    );
    let ver_cloth_130 = make_project_version(
        ("vc-130", "proj-cloth"),
        "cloth-config-15.0.130-fabric.jar",
        format!("{}/dl/cloth-config-15.0.130-fabric.jar", server.uri()),
        &cloth_130_bytes,
        vec![],
        "1.21.1",
    );
    let ver_a = make_project_version(
        ("va", "proj-mod-a"),
        "mod-a.jar",
        format!("{}/dl/mod-a.jar", server.uri()),
        mod_a_bytes,
        vec![required_dep("proj-cloth", Some("vc-128"))],
        "1.21.1",
    );
    let ver_b = make_project_version(
        ("vb", "proj-mod-b"),
        "mod-b.jar",
        format!("{}/dl/mod-b.jar", server.uri()),
        mod_b_bytes,
        vec![required_dep("proj-cloth", Some("vc-130"))],
        "1.21.1",
    );

    Mock::given(method("GET"))
        .and(path("/version/vc-128"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_delay(Duration::from_millis(50))
                .set_body_json(&ver_cloth_128),
        )
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/version/vc-130"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_delay(Duration::from_millis(50))
                .set_body_json(&ver_cloth_130),
        )
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/dl/cloth-config-15.0.128-fabric.jar"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_delay(Duration::from_millis(50))
                .set_body_bytes(cloth_128_bytes.as_slice()),
        )
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/dl/cloth-config-15.0.130-fabric.jar"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_delay(Duration::from_millis(50))
                .set_body_bytes(cloth_130_bytes.as_slice()),
        )
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/dl/mod-a.jar"))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(mod_a_bytes.as_slice()))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/dl/mod-b.jar"))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(mod_b_bytes.as_slice()))
        .mount(&server)
        .await;

    let target_a = InstallTarget::InstanceDir {
        instance_id: inst.manifest.id.clone(),
        kind: ResourceKind::Mod,
    };
    let target_b = target_a.clone();
    let opts = ModrinthInstallOptions {
        game_version: Some("1.21.1".to_owned()),
        loader: Some("fabric".to_owned()),
        lookup_existing_hashes_online: false,
        ..ModrinthInstallOptions::default()
    };

    let (res_a, res_b) = tokio::join!(
        installer_a.install_version(&ver_a, &target_a, &opts, CancellationToken::new()),
        installer_b.install_version(&ver_b, &target_b, &opts, CancellationToken::new()),
    );
    let report_a = res_a.unwrap();
    let report_b = res_b.unwrap();

    let total_installed_deps = report_a.dependencies.len() + report_b.dependencies.len();
    assert_eq!(total_installed_deps, 1);
    assert_eq!(
        report_a.skipped_existing_projects.len() + report_b.skipped_existing_projects.len(),
        1
    );

    let mut files: Vec<String> = fs::read_dir(inst.mods_dir())
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    files.sort();
    let cloth_files: Vec<&String> = files
        .iter()
        .filter(|name| name.starts_with("cloth-config-"))
        .collect();
    assert_eq!(cloth_files.len(), 1);
    assert_eq!(files.len(), 3);
    assert!(inst.mods_dir().join("mod-a.jar").is_file());
    assert!(inst.mods_dir().join("mod-b.jar").is_file());

    let indexed_views = mgr
        .list_instance_resources(&inst.manifest.id, Some(ResourceKind::Mod))
        .unwrap();
    assert_eq!(indexed_views.len(), 3);
}

#[tokio::test]
async fn reinstalling_project_version_replaces_old_version_and_disabled_file() {
    let server = MockServer::start().await;
    let temp = TempDirGuard::new("mr-replace-old");
    let (installer, mgr) = make_modrinth_installer(&server.uri(), temp.path());
    let inst = mgr
        .instances()
        .create(CreateInstanceRequest::new("ReplaceOld", "1.21.1"))
        .unwrap();

    let v1_bytes = b"mymod-v1-content";
    let v2_bytes = b"mymod-v2-content";
    let v3_bytes = b"mymod-v3-content";

    let ver_1 = make_project_version(
        ("v1", "proj-mymod"),
        "mymod-1.0.jar",
        format!("{}/dl/mymod-1.0.jar", server.uri()),
        v1_bytes,
        vec![],
        "1.21.1",
    );
    let ver_2 = make_project_version(
        ("v2", "proj-mymod"),
        "mymod-2.0.jar",
        format!("{}/dl/mymod-2.0.jar", server.uri()),
        v2_bytes,
        vec![],
        "1.21.1",
    );
    let ver_3 = make_project_version(
        ("v3", "proj-mymod"),
        "mymod-3.0.jar",
        format!("{}/dl/mymod-3.0.jar", server.uri()),
        v3_bytes,
        vec![],
        "1.21.1",
    );

    for (name, bytes) in [
        ("mymod-1.0.jar", v1_bytes.as_slice()),
        ("mymod-2.0.jar", v2_bytes.as_slice()),
        ("mymod-3.0.jar", v3_bytes.as_slice()),
    ] {
        Mock::given(method("GET"))
            .and(path(format!("/dl/{name}")))
            .respond_with(ResponseTemplate::new(200).set_body_bytes(bytes))
            .mount(&server)
            .await;
    }

    let target = InstallTarget::InstanceDir {
        instance_id: inst.manifest.id.clone(),
        kind: ResourceKind::Mod,
    };
    let opts = ModrinthInstallOptions {
        lookup_existing_hashes_online: false,
        ..ModrinthInstallOptions::default()
    };

    installer
        .install_version(&ver_1, &target, &opts, CancellationToken::new())
        .await
        .unwrap();
    assert!(inst.mods_dir().join("mymod-1.0.jar").is_file());

    installer
        .install_version(&ver_2, &target, &opts, CancellationToken::new())
        .await
        .unwrap();
    assert!(!inst.mods_dir().join("mymod-1.0.jar").exists());
    assert!(inst.mods_dir().join("mymod-2.0.jar").is_file());

    let views_after_v2 = mgr
        .list_instance_resources(&inst.manifest.id, Some(ResourceKind::Mod))
        .unwrap();
    assert_eq!(views_after_v2.len(), 1);
    assert_eq!(
        views_after_v2[0].reference.relative_path,
        "mods/mymod-2.0.jar"
    );

    // 禁用旧版本后再次安装新版本，旧的 .disabled 文件与索引也应一并清理
    mgr.set_resource_enabled(&inst.manifest.id, "mods/mymod-2.0.jar", false)
        .unwrap();
    assert!(inst.mods_dir().join("mymod-2.0.jar.disabled").is_file());

    installer
        .install_version(&ver_3, &target, &opts, CancellationToken::new())
        .await
        .unwrap();
    assert!(!inst.mods_dir().join("mymod-2.0.jar.disabled").exists());
    assert!(inst.mods_dir().join("mymod-3.0.jar").is_file());

    let views_after_v3 = mgr
        .list_instance_resources(&inst.manifest.id, Some(ResourceKind::Mod))
        .unwrap();
    assert_eq!(views_after_v3.len(), 1);
    assert_eq!(
        views_after_v3[0].reference.relative_path,
        "mods/mymod-3.0.jar"
    );
    assert!(views_after_v3[0].reference.enabled);
}

#[tokio::test]
async fn dependency_install_skips_when_local_unindexed_mod_with_same_mod_id_exists() {
    let server = MockServer::start().await;
    let temp = TempDirGuard::new("mr-modid-dep");
    let (installer, mgr) = make_modrinth_installer(&server.uri(), temp.path());
    let inst = mgr
        .instances()
        .create(CreateInstanceRequest::new("ModIdDedup", "1.21.1"))
        .unwrap();

    // 手动放入 mods/ 目录（未提前调用 sync_instance，且无 modrinth_project_id）
    let local_cloth_bytes = build_zip(&[(
        "fabric.mod.json",
        br#"{"schemaVersion":1,"id":"cloth-config","version":"15.0.128","name":"Cloth Config"}"#,
    )]);
    fs::create_dir_all(inst.mods_dir()).unwrap();
    fs::write(
        inst.mods_dir().join("cloth-config-local.jar"),
        &local_cloth_bytes,
    )
    .unwrap();

    let remote_cloth_bytes = build_zip(&[(
        "fabric.mod.json",
        br#"{"schemaVersion":1,"id":"cloth-config","version":"15.0.130","name":"Cloth Config"}"#,
    )]);
    let main_bytes = build_zip(&[(
        "fabric.mod.json",
        br#"{"schemaVersion":1,"id":"my-main-mod","version":"1.0.0","name":"My Main Mod"}"#,
    )]);

    let ver_cloth = make_project_version(
        ("vc-130", "proj-cloth"),
        "cloth-config-15.0.130-fabric.jar",
        format!("{}/dl/cloth-config-15.0.130-fabric.jar", server.uri()),
        &remote_cloth_bytes,
        vec![],
        "1.21.1",
    );
    let ver_main = make_project_version(
        ("vm", "proj-main"),
        "main-mod.jar",
        format!("{}/dl/main-mod.jar", server.uri()),
        &main_bytes,
        vec![required_dep("proj-cloth", Some("vc-130"))],
        "1.21.1",
    );

    Mock::given(method("GET"))
        .and(path("/version/vc-130"))
        .respond_with(ResponseTemplate::new(200).set_body_json(&ver_cloth))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/dl/cloth-config-15.0.130-fabric.jar"))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(remote_cloth_bytes.as_slice()))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/dl/main-mod.jar"))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(main_bytes.as_slice()))
        .mount(&server)
        .await;

    let report = installer
        .install_version(
            &ver_main,
            &InstallTarget::InstanceDir {
                instance_id: inst.manifest.id.clone(),
                kind: ResourceKind::Mod,
            },
            &ModrinthInstallOptions {
                game_version: Some("1.21.1".to_owned()),
                loader: Some("fabric".to_owned()),
                lookup_existing_hashes_online: false,
                ..ModrinthInstallOptions::default()
            },
            CancellationToken::new(),
        )
        .await
        .unwrap();

    assert!(report.dependencies.is_empty());
    assert_eq!(
        report.skipped_existing_projects,
        vec!["proj-cloth".to_owned()]
    );
    assert!(inst.mods_dir().join("cloth-config-local.jar").is_file());
    assert!(
        !inst
            .mods_dir()
            .join("cloth-config-15.0.130-fabric.jar")
            .exists()
    );
    assert!(inst.mods_dir().join("main-mod.jar").is_file());

    let views = mgr
        .list_instance_resources(&inst.manifest.id, Some(ResourceKind::Mod))
        .unwrap();
    assert_eq!(views.len(), 2);
}

trait ReportKindExt {
    fn reference_kind(&self) -> ResourceKind;
}

impl ReportKindExt for ModrinthInstallReport {
    fn reference_kind(&self) -> ResourceKind {
        self.root.reference.kind
    }
}

struct InstallerTestMirror {
    base_url: String,
    success_reports: Arc<AtomicUsize>,
    failure_reports: Arc<AtomicUsize>,
}

impl MirrorProvider for InstallerTestMirror {
    fn resolve_candidates(
        &self,
        kind: NetResourceKind,
        official_url: &str,
    ) -> silex_core::Result<Vec<String>> {
        if kind == NetResourceKind::CommunityCdn
            && let Some(rest) = official_url.strip_prefix("https://cdn.modrinth.com/")
        {
            return Ok(vec![
                format!("{}/mcim-mirror/{rest}", self.base_url),
                format!("{}/official-fallback/{rest}", self.base_url),
            ]);
        }
        Ok(vec![official_url.to_owned()])
    }

    fn report_success(&self, _candidate_url: &str, _latency: Duration) {
        self.success_reports.fetch_add(1, Ordering::Relaxed);
    }

    fn report_failure(&self, _candidate_url: &str, _is_rate_limited: bool) {
        self.failure_reports.fetch_add(1, Ordering::Relaxed);
    }
}

struct FlakyDownloadResponder {
    fail_times: usize,
    hits: Arc<AtomicUsize>,
    body: Vec<u8>,
}

impl Respond for FlakyDownloadResponder {
    fn respond(&self, _request: &Request) -> ResponseTemplate {
        let current = self.hits.fetch_add(1, Ordering::SeqCst);
        if current < self.fail_times {
            ResponseTemplate::new(503)
        } else {
            ResponseTemplate::new(200).set_body_bytes(self.body.clone())
        }
    }
}

#[tokio::test]
async fn single_file_download_retries_transient_errors_and_reports_mirror_health() {
    let server = MockServer::start().await;
    let temp = TempDirGuard::new("mr-retry-mirror");
    let http = build_http_client(&HttpClientOptions::default()).unwrap();

    let success_reports = Arc::new(AtomicUsize::new(0));
    let failure_reports = Arc::new(AtomicUsize::new(0));
    let mirror = Arc::new(InstallerTestMirror {
        base_url: server.uri(),
        success_reports: Arc::clone(&success_reports),
        failure_reports: Arc::clone(&failure_reports),
    });

    let client = ModrinthClient::with_config(
        http,
        ModrinthClientConfig {
            base_url: server.uri(),
            ..ModrinthClientConfig::default()
        },
    )
    .with_mirror_provider(mirror);
    let mgr = ResourceManager::from_root(temp.path()).unwrap();
    let installer = ModrinthInstaller::new(client, mgr);

    let payload = b"transient-recovered-single-mod-jar";
    let ver = make_project_version(
        ("v-retry", "proj-retry"),
        "retry-mod.jar",
        "https://cdn.modrinth.com/data/retry/retry-mod.jar".to_owned(),
        payload,
        vec![],
        "1.21.1",
    );

    // 镜像持续 502，官方源首轮 503、第二轮恢复 200
    Mock::given(method("GET"))
        .and(path("/mcim-mirror/data/retry/retry-mod.jar"))
        .respond_with(ResponseTemplate::new(502))
        .mount(&server)
        .await;
    let official_hits = Arc::new(AtomicUsize::new(0));
    Mock::given(method("GET"))
        .and(path("/official-fallback/data/retry/retry-mod.jar"))
        .respond_with(FlakyDownloadResponder {
            fail_times: 1,
            hits: Arc::clone(&official_hits),
            body: payload.to_vec(),
        })
        .mount(&server)
        .await;

    let (blob, dedup) = installer
        .download_file_to_blob(
            ver.primary_file().unwrap(),
            ResourceKind::Mod,
            Some(("proj-retry", "v-retry")),
            CancellationToken::new(),
        )
        .await
        .unwrap();

    assert!(!dedup);
    assert_eq!(
        blob.hashes.sha512,
        compute_hashes_from_bytes(payload).sha512
    );
    assert_eq!(official_hits.load(Ordering::SeqCst), 2);
    assert!(failure_reports.load(Ordering::Relaxed) >= 2);
    assert_eq!(success_reports.load(Ordering::Relaxed), 1);
}

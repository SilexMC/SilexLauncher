//! Modrinth 安装器、传递前置依赖解析、循环检测、数据包与 CoW 更新测试。

use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use silex_content::error::ContentError;
use silex_content::modrinth::{
    DependencyType, FileHashes, InstallTarget, ModrinthClient, ModrinthClientConfig,
    ModrinthInstallOptions, ModrinthInstaller, ProjectVersion, VersionDependency, VersionFile,
    VersionType,
};
use silex_content::store::{ResourceKind, ResourceManager, compute_hashes_from_bytes};
use silex_core::CoreError;
use silex_core::instance::CreateInstanceRequest;
use silex_core::net::{HttpClientOptions, build_http_client};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

struct TempRoot {
    path: PathBuf,
}

impl TempRoot {
    fn new(label: &str) -> Self {
        let path = std::env::temp_dir().join(format!("silex-mr-{label}-{}", Uuid::new_v4()));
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
            let _ = silex_content::store::set_readonly(&p, false);
        }
    }
    Ok(())
}

fn make_installer(base_url: &str, root: &Path) -> (ModrinthInstaller, ResourceManager) {
    let http = build_http_client(&HttpClientOptions::default()).unwrap();
    let client = ModrinthClient::with_config(
        http,
        ModrinthClientConfig {
            base_url: base_url.to_owned(),
            max_retries: 1,
            initial_backoff: Duration::from_millis(5),
            max_backoff: Duration::from_millis(20),
            max_response_bytes: 1024 * 1024,
            ..ModrinthClientConfig::default()
        },
    );
    let mgr = ResourceManager::from_root(root).unwrap();
    (ModrinthInstaller::new(client, mgr.clone()), mgr)
}

fn make_version(
    id: &str,
    project_id: &str,
    filename: &str,
    url: String,
    bytes: &[u8],
    deps: Vec<VersionDependency>,
) -> ProjectVersion {
    let h = compute_hashes_from_bytes(bytes);
    ProjectVersion {
        id: id.to_owned(),
        project_id: project_id.to_owned(),
        name: format!("{project_id} {id}"),
        version_number: id.to_owned(),
        changelog: None,
        dependencies: deps,
        game_versions: vec!["1.20.1".to_owned()],
        version_type: VersionType::Release,
        loaders: vec!["fabric".to_owned()],
        featured: true,
        date_published: None,
        downloads: 1,
        files: vec![VersionFile {
            hashes: FileHashes {
                sha512: h.sha512,
                sha1: h.sha1,
            },
            url,
            filename: filename.to_owned(),
            primary: true,
            size: h.size,
            file_type: None,
        }],
    }
}

fn req_dep(project_id: &str, version_id: Option<&str>) -> VersionDependency {
    VersionDependency {
        version_id: version_id.map(str::to_owned),
        project_id: Some(project_id.to_owned()),
        file_name: None,
        dependency_type: DependencyType::Required,
    }
}

#[tokio::test]
async fn installs_transitive_and_diamond_dependencies() {
    let server = MockServer::start().await;
    let temp = TempRoot::new("deps");
    let (installer, mgr) = make_installer(&server.uri(), temp.path());
    let inst = mgr
        .instances()
        .create(CreateInstanceRequest::new("Test", "1.20.1"))
        .unwrap();

    let d_bytes = b"mod-d-content";
    let c_bytes = b"mod-c-content";
    let b_bytes = b"mod-b-content";
    let a_bytes = b"mod-a-content";

    let ver_d = make_version(
        "vd",
        "proj-d",
        "d.jar",
        format!("{}/dl/d.jar", server.uri()),
        d_bytes,
        vec![],
    );
    let ver_c = make_version(
        "vc",
        "proj-c",
        "c.jar",
        format!("{}/dl/c.jar", server.uri()),
        c_bytes,
        vec![req_dep("proj-d", Some("vd"))],
    );
    let ver_b = make_version(
        "vb",
        "proj-b",
        "b.jar",
        format!("{}/dl/b.jar", server.uri()),
        b_bytes,
        vec![req_dep("proj-c", None), req_dep("proj-d", Some("vd"))],
    );
    let ver_a = make_version(
        "va",
        "proj-a",
        "a.jar",
        format!("{}/dl/a.jar", server.uri()),
        a_bytes,
        vec![req_dep("proj-b", Some("vb"))],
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
    let temp = TempRoot::new("cycle");
    let (installer, mgr) = make_installer(&server.uri(), temp.path());
    let inst = mgr
        .instances()
        .create(CreateInstanceRequest::new("Cycle", "1.20.1"))
        .unwrap();

    let ver_b = make_version(
        "vb",
        "proj-b",
        "b.jar",
        format!("{}/dl/b.jar", server.uri()),
        b"b",
        vec![req_dep("proj-a", Some("va"))],
    );
    let ver_a = make_version(
        "va",
        "proj-a",
        "a.jar",
        format!("{}/dl/a.jar", server.uri()),
        b"a",
        vec![req_dep("proj-b", Some("vb"))],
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
    let temp = TempRoot::new("dedup");
    let (installer, mgr) = make_installer(&server.uri(), temp.path());
    let inst = mgr
        .instances()
        .create(CreateInstanceRequest::new("Dedup", "1.20.1"))
        .unwrap();

    let dep_bytes = b"existing-dep-jar";
    let main_bytes = b"main-mod-jar";
    let dep_ver = make_version(
        "vd",
        "proj-dep",
        "dep.jar",
        format!("{}/dl/dep.jar", server.uri()),
        dep_bytes,
        vec![],
    );
    let main_ver = make_version(
        "vm",
        "proj-main",
        "main.jar",
        format!("{}/dl/main.jar", server.uri()),
        main_bytes,
        vec![req_dep("proj-dep", Some("vd"))],
    );

    // 模拟用户手动拖入依赖（无 Modrinth 缓存，仅靠 SHA-512 反查识别）
    fs::write(inst.mods_dir().join("dep.jar"), dep_bytes).unwrap();
    mgr.sync_instance(&inst.manifest.id).unwrap();
    // 提前将 main_bytes 纳管入全局库与 SQLite 索引，测试零网络秒跳过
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
    let temp = TempRoot::new("cow");
    let (installer, mgr) = make_installer(&server.uri(), temp.path());
    let inst1 = mgr
        .instances()
        .create(CreateInstanceRequest::new("Inst1", "1.20.1"))
        .unwrap();
    let inst2 = mgr
        .instances()
        .create(CreateInstanceRequest::new("Inst2", "1.20.1"))
        .unwrap();

    // 1. 数据包安装到指定存档
    let dp_bytes = b"datapack-zip";
    let dp_ver = make_version(
        "dp1",
        "proj-dp",
        "cool-dp.zip",
        format!("{}/dl/cool-dp.zip", server.uri()),
        dp_bytes,
        vec![],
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

    // 2. 两实例共享旧版模组 blob，仅更新禁用态的实例 1
    let old_bytes = b"old-mod-v1";
    let new_bytes = b"new-mod-v2-content";
    let old_ver = make_version(
        "v1",
        "proj-mod",
        "mymod-1.0.jar",
        format!("{}/dl/mymod-1.0.jar", server.uri()),
        old_bytes,
        vec![],
    );
    let new_ver = make_version(
        "v2",
        "proj-mod",
        "mymod-2.0.jar",
        format!("{}/dl/mymod-2.0.jar", server.uri()),
        new_bytes,
        vec![],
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

    let update_report = installer
        .update_instance_resources(
            &inst1.manifest.id,
            Some(ResourceKind::Mod),
            "1.20.1",
            Some("fabric"),
            CancellationToken::new(),
        )
        .await
        .unwrap();

    assert_eq!(update_report.updated.len(), 1);
    let updated_item = &update_report.updated[0];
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

    // 实例 2 与旧 blob 均不受污染，旧 blob 仍保持只读保护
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
    let temp = TempRoot::new("tampered");
    let (installer, mgr) = make_installer(&server.uri(), temp.path());
    let ver = make_version(
        "vt",
        "proj-t",
        "t.jar",
        format!("{}/dl/t.jar", server.uri()),
        b"expected-bytes",
        vec![],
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
    let leftover = fs::read_dir(&tmp_dir).map(|it| it.count()).unwrap_or(0);
    assert_eq!(leftover, 0);
}

trait ReportKindExt {
    fn reference_kind(&self) -> ResourceKind;
}

impl ReportKindExt for silex_content::modrinth::ModrinthInstallReport {
    fn reference_kind(&self) -> ResourceKind {
        self.root.reference.kind
    }
}

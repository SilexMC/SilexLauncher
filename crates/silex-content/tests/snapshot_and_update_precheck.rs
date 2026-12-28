//! 实例快照、滚动淘汰、GC 保护、一键回滚与更新前必需前置依赖预检集成测试。

use std::collections::HashMap;
use std::error::Error;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

type TestResult = Result<(), Box<dyn Error>>;

use silex_content::error::ContentError;
use silex_content::modrinth::{
    DependencyType, FileHashes, ModrinthClient, ModrinthClientConfig, ModrinthInstaller,
    ProjectVersion, VersionDependency, VersionFile, VersionType,
};
use silex_content::store::{
    DEFAULT_MAX_SNAPSHOTS_PER_INSTANCE, ResourceKind, ResourceManager, SnapshotReason,
    compute_hashes_from_bytes, set_readonly,
};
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
    fn new(label: &str) -> Result<Self, std::io::Error> {
        let path = std::env::temp_dir().join(format!("silex-snap-{label}-{}", Uuid::new_v4()));
        fs::create_dir_all(&path)?;
        Ok(Self { path })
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

fn make_installer(
    base_url: &str,
    root: &Path,
) -> Result<(ModrinthInstaller, ResourceManager), Box<dyn Error>> {
    let http = build_http_client(&HttpClientOptions::default())?;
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
    let mgr = ResourceManager::from_root(root)?;
    Ok((ModrinthInstaller::new(client, mgr.clone()), mgr))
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
        game_versions: vec!["1.21.1".to_owned()],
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

#[test]
fn snapshot_rolling_retention_and_gc_protection_work_end_to_end() -> TestResult {
    let tmp = TempRoot::new("gc-retention")?;
    let mgr = ResourceManager::from_root(tmp.path())?;
    let inst = mgr
        .instances()
        .create(CreateInstanceRequest::new("Test", "1.21.1").with_custom_id("inst-snap"))?;

    // 放入初始模组 v1 并同步纳管
    let mods_dir = inst.instance_dir.join("mods");
    fs::create_dir_all(&mods_dir)?;
    let mod_v1 = mods_dir.join("alpha-1.0.jar");
    fs::write(&mod_v1, b"alpha-v1-payload")?;
    mgr.sync_instance("inst-snap")?;

    let v1_sha256 = compute_hashes_from_bytes(b"alpha-v1-payload").sha256;

    // 连续创建 4 份快照（默认上限 3），验证最旧的第 1 份被自动滚动淘汰
    assert_eq!(DEFAULT_MAX_SNAPSHOTS_PER_INSTANCE, 3);
    let snap1 = mgr.create_instance_snapshot("inst-snap", SnapshotReason::Manual)?;
    let snap2 = mgr.create_instance_snapshot("inst-snap", SnapshotReason::VersionSwitch)?;
    let snap3 = mgr.create_instance_snapshot("inst-snap", SnapshotReason::BatchUpdate)?;
    let snap4 = mgr.create_instance_snapshot("inst-snap", SnapshotReason::BatchUpdate)?;

    let listed = mgr.list_instance_snapshots("inst-snap")?;
    assert_eq!(listed.len(), 3);
    assert_eq!(listed[0].id, snap4.id);
    assert_eq!(listed[1].id, snap3.id);
    assert_eq!(listed[2].id, snap2.id);
    assert!(listed.iter().all(|s| s.id != snap1.id));

    // 移除实例中的 v1 模组后，v1 blob 仍受快照保护，不应被判定为孤儿或被 GC 删除
    mgr.remove_resource("inst-snap", "mods/alpha-1.0.jar")?;
    assert!(mgr.index().list_referenced_sha256()?.contains(&v1_sha256));
    assert!(mgr.index().list_orphan_blobs()?.is_empty());

    let stats_protected = mgr.storage_stats()?;
    assert_eq!(stats_protected.total_blobs, 1);
    assert_eq!(stats_protected.referenced_blobs, 1);
    assert_eq!(stats_protected.snapshot_only_blobs, 1);
    assert_eq!(
        stats_protected.snapshot_only_bytes,
        b"alpha-v1-payload".len() as u64
    );
    assert_eq!(stats_protected.orphan_blobs, 0);

    let gc_protected = mgr.collect_garbage()?;
    assert_eq!(gc_protected.removed_blobs, 0);
    assert!(mgr.blobs().contains(&v1_sha256)?);

    // 删除该实例所有快照后，v1 blob 转为孤儿，统计与 GC 均能正常回收
    let deleted = mgr.delete_all_instance_snapshots("inst-snap")?;
    assert_eq!(deleted, 3);
    assert!(!mgr.index().list_referenced_sha256()?.contains(&v1_sha256));
    assert_eq!(mgr.index().list_orphan_blobs()?.len(), 1);

    let stats_orphan = mgr.storage_stats()?;
    assert_eq!(stats_orphan.snapshot_only_blobs, 0);
    assert_eq!(stats_orphan.orphan_blobs, 1);
    assert_eq!(stats_orphan.orphan_bytes, b"alpha-v1-payload".len() as u64);

    let gc_after = mgr.collect_garbage()?;
    assert_eq!(gc_after.removed_blobs, 1);
    assert!(!mgr.blobs().contains(&v1_sha256)?);
    Ok(())
}

#[test]
fn rollback_rejects_missing_cas_blob_without_touching_current_dir() -> TestResult {
    let tmp = TempRoot::new("missing-blob")?;
    let mgr = ResourceManager::from_root(tmp.path())?;
    let inst = mgr
        .instances()
        .create(CreateInstanceRequest::new("MissingTest", "1.21.1").with_custom_id("inst-miss"))?;

    let mods_dir = inst.instance_dir.join("mods");
    fs::create_dir_all(&mods_dir)?;
    fs::write(mods_dir.join("mod-old.jar"), b"old-bytes")?;
    mgr.sync_instance("inst-miss")?;

    let old_sha256 = compute_hashes_from_bytes(b"old-bytes").sha256;
    let snap = mgr.create_instance_snapshot("inst-miss", SnapshotReason::BatchUpdate)?;

    // 替换为新文件
    mgr.remove_resource("inst-miss", "mods/mod-old.jar")?;
    fs::write(mods_dir.join("mod-new.jar"), b"new-bytes")?;
    mgr.sync_instance("inst-miss")?;

    // 人为破坏 CAS 中旧 blob 文件
    let old_blob_path = mgr
        .blobs()
        .get_path(&old_sha256)?
        .ok_or("old blob path must exist")?;
    set_readonly(&old_blob_path, false)?;
    fs::remove_file(&old_blob_path)?;

    // 回滚应因缺少 CAS blob 失败，且不破坏当前目录与索引
    let err = mgr
        .rollback_instance_snapshot("inst-miss", &snap.id)
        .err()
        .ok_or("rollback must fail when CAS blob is missing")?;
    assert!(matches!(err, ContentError::SnapshotRollback { .. }));
    assert!(mods_dir.join("mod-new.jar").is_file());
    assert!(!mods_dir.join("mod-old.jar").exists());

    let refs = mgr.list_instance_resources("inst-miss", None)?;
    assert_eq!(refs.len(), 1);
    assert_eq!(refs[0].reference.relative_path, "mods/mod-new.jar");
    Ok(())
}

#[tokio::test]
async fn precheck_batch_update_and_rollback_restore_files_disabled_state_and_clean_new_deps()
-> TestResult {
    let server = MockServer::start().await;
    let tmp = TempRoot::new("batch-rollback")?;
    let (installer, mgr) = make_installer(&server.uri(), tmp.path())?;

    let inst = mgr
        .instances()
        .create(CreateInstanceRequest::new("Main", "1.21.1").with_custom_id("inst-main"))?;

    // 准备 3 个初始模组：
    // 1. core-mod (v1, enabled) -> 将更新为 core-mod-2.0.jar，并新增 required 依赖 new-lib + 已存在依赖 existing-lib
    // 2. opt-mod (v1, .disabled) -> 将更新为 opt-mod-2.0.jar.disabled（保留禁用状态）
    // 3. existing-lib (v1, enabled) -> 已安装，无更新，预检必须跳过它
    let core_v1_bytes = b"core-mod-v1-bytes";
    let opt_v1_bytes = b"opt-mod-v1-bytes";
    let existing_lib_bytes = b"existing-lib-v1-bytes";

    let mods_dir = inst.instance_dir.join("mods");
    fs::create_dir_all(&mods_dir)?;
    fs::write(mods_dir.join("core-mod-1.0.jar"), core_v1_bytes)?;
    fs::write(mods_dir.join("opt-mod-1.0.jar.disabled"), opt_v1_bytes)?;
    fs::write(mods_dir.join("existing-lib-1.0.jar"), existing_lib_bytes)?;
    mgr.sync_instance("inst-main")?;

    // 写入 Modrinth 项目映射缓存（模拟已安装来源）
    let core_v1_h = compute_hashes_from_bytes(core_v1_bytes);
    let opt_v1_h = compute_hashes_from_bytes(opt_v1_bytes);
    let existing_lib_h = compute_hashes_from_bytes(existing_lib_bytes);

    mgr.index()
        .update_modrinth_cache(&core_v1_h.sha256, Some("proj-core"), Some("ver-core-1"))?;
    mgr.index()
        .update_modrinth_cache(&opt_v1_h.sha256, Some("proj-opt"), Some("ver-opt-1"))?;
    mgr.index().update_modrinth_cache(
        &existing_lib_h.sha256,
        Some("proj-existing-lib"),
        Some("ver-existing-1"),
    )?;

    // 更新前创建实例快照
    let snapshot = mgr.create_instance_snapshot("inst-main", SnapshotReason::BatchUpdate)?;
    assert_eq!(snapshot.resource_count, 3);

    // 构造远端新版本与新增前置依赖
    let core_v2_bytes = b"core-mod-v2-bytes-updated";
    let opt_v2_bytes = b"opt-mod-v2-bytes-updated";
    let new_lib_bytes = b"new-required-lib-v1-bytes";

    let core_v2 = make_version(
        "ver-core-2",
        "proj-core",
        "core-mod-2.0.jar",
        format!("{}/cdn/core-mod-2.0.jar", server.uri()),
        core_v2_bytes,
        vec![
            req_dep("proj-new-lib", Some("ver-new-lib-1")),
            req_dep("proj-existing-lib", Some("ver-existing-1")),
        ],
    );
    let opt_v2 = make_version(
        "ver-opt-2",
        "proj-opt",
        "opt-mod-2.0.jar",
        format!("{}/cdn/opt-mod-2.0.jar", server.uri()),
        opt_v2_bytes,
        vec![req_dep("proj-new-lib", Some("ver-new-lib-1"))],
    );
    let new_lib_v1 = make_version(
        "ver-new-lib-1",
        "proj-new-lib",
        "new-lib-1.0.jar",
        format!("{}/cdn/new-lib-1.0.jar", server.uri()),
        new_lib_bytes,
        vec![],
    );

    let mut latest_map = HashMap::new();
    latest_map.insert(core_v1_h.sha512.clone(), core_v2);
    latest_map.insert(opt_v1_h.sha512.clone(), opt_v2);

    Mock::given(method("POST"))
        .and(path("/version_files/update"))
        .respond_with(ResponseTemplate::new(200).set_body_json(&latest_map))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/version/ver-new-lib-1"))
        .respond_with(ResponseTemplate::new(200).set_body_json(&new_lib_v1))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/cdn/core-mod-2.0.jar"))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(core_v2_bytes.to_vec()))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/cdn/opt-mod-2.0.jar"))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(opt_v2_bytes.to_vec()))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/cdn/new-lib-1.0.jar"))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(new_lib_bytes.to_vec()))
        .mount(&server)
        .await;

    // 1. 检查更新并执行更新前依赖预检
    let candidates = installer
        .check_instance_updates(
            "inst-main",
            Some(ResourceKind::Mod),
            "1.21.1",
            Some("fabric"),
            CancellationToken::new(),
        )
        .await?;
    assert_eq!(candidates.len(), 2);

    let dep_plan = installer
        .plan_update_dependencies(
            "inst-main",
            &candidates,
            "1.21.1",
            Some("fabric"),
            CancellationToken::new(),
        )
        .await?;
    // proj-new-lib 被两个候选同时依赖，应去重为 1 条且记录两个触发源；proj-existing-lib 应被跳过
    assert_eq!(dep_plan.missing_dependencies.len(), 1);
    assert_eq!(
        dep_plan.missing_dependencies[0].version.project_id,
        "proj-new-lib"
    );
    assert_eq!(
        dep_plan.missing_dependencies[0].required_by_projects.len(),
        2
    );
    assert_eq!(
        dep_plan.skipped_existing_projects,
        vec!["proj-existing-lib".to_owned()]
    );

    // 2. 执行批量更新（含自动补装新增前置依赖）
    let report = installer
        .update_instance_resources(
            "inst-main",
            Some(ResourceKind::Mod),
            "1.21.1",
            Some("fabric"),
            CancellationToken::new(),
        )
        .await?;
    assert_eq!(report.updated.len(), 2);
    assert_eq!(report.installed_dependencies.len(), 1);
    assert_eq!(report.installed_dependencies[0].project_id, "proj-new-lib");

    // 验证更新后磁盘状态：旧文件名消失、新文件名存在、.disabled 保留、新增依赖落盘
    assert!(!mods_dir.join("core-mod-1.0.jar").exists());
    assert!(!mods_dir.join("opt-mod-1.0.jar.disabled").exists());
    assert!(mods_dir.join("core-mod-2.0.jar").is_file());
    assert!(mods_dir.join("opt-mod-2.0.jar.disabled").is_file());
    assert!(mods_dir.join("new-lib-1.0.jar").is_file());
    assert!(mods_dir.join("existing-lib-1.0.jar").is_file());

    // 3. 执行一键回滚到更新前快照
    let rollback = mgr.rollback_instance_snapshot("inst-main", &snapshot.id)?;
    assert_eq!(rollback.snapshot_id, snapshot.id);
    assert_eq!(rollback.removed, 3); // core-mod-2.0.jar, opt-mod-2.0.jar.disabled, new-lib-1.0.jar
    assert_eq!(rollback.restored, 2); // core-mod-1.0.jar, opt-mod-1.0.jar.disabled
    assert_eq!(rollback.unchanged, 1); // existing-lib-1.0.jar

    // 验证磁盘文件完全还原且无残留
    assert!(mods_dir.join("core-mod-1.0.jar").is_file());
    assert!(mods_dir.join("opt-mod-1.0.jar.disabled").is_file());
    assert!(mods_dir.join("existing-lib-1.0.jar").is_file());
    assert!(!mods_dir.join("core-mod-2.0.jar").exists());
    assert!(!mods_dir.join("opt-mod-2.0.jar.disabled").exists());
    assert!(!mods_dir.join("new-lib-1.0.jar").exists());

    assert_eq!(fs::read(mods_dir.join("core-mod-1.0.jar"))?, core_v1_bytes);
    assert_eq!(
        fs::read(mods_dir.join("opt-mod-1.0.jar.disabled"))?,
        opt_v1_bytes
    );

    // 验证 SQLite 索引完全还原
    let restored_refs = mgr.list_instance_resources("inst-main", None)?;
    assert_eq!(restored_refs.len(), 3);
    let by_path: HashMap<String, _> = restored_refs
        .into_iter()
        .map(|v| (v.reference.relative_path.clone(), v.reference))
        .collect();
    let core_ref = by_path
        .get("mods/core-mod-1.0.jar")
        .ok_or("core-mod-1.0.jar must be indexed")?;
    assert_eq!(core_ref.blob_sha256, core_v1_h.sha256);
    assert!(core_ref.enabled);

    let opt_ref = by_path
        .get("mods/opt-mod-1.0.jar.disabled")
        .ok_or("opt-mod-1.0.jar.disabled must be indexed")?;
    assert_eq!(opt_ref.blob_sha256, opt_v1_h.sha256);
    assert!(!opt_ref.enabled);

    let existing_ref = by_path
        .get("mods/existing-lib-1.0.jar")
        .ok_or("existing-lib-1.0.jar must be indexed")?;
    assert_eq!(existing_ref.blob_sha256, existing_lib_h.sha256);
    Ok(())
}

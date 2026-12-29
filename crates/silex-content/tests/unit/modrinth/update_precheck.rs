//! 更新前必需前置依赖预检、批量更新与一键回滚端到端集成测试。

use std::collections::HashMap;
use std::error::Error;
use std::fs;

use crate::store::{ResourceKind, SnapshotReason, compute_hashes_from_bytes};
use silex_core::instance::CreateInstanceRequest;
use tokio_util::sync::CancellationToken;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

use crate::test_common::{
    TempDirGuard, make_modrinth_installer, make_project_version, required_dep,
};

type TestResult = Result<(), Box<dyn Error>>;

#[tokio::test]
async fn precheck_batch_update_and_rollback_restore_files_disabled_state_and_clean_new_deps()
-> TestResult {
    let server = MockServer::start().await;
    let tmp = TempDirGuard::new("batch-rollback");
    let (installer, mgr) = make_modrinth_installer(&server.uri(), tmp.path());

    let inst = mgr
        .instances()
        .create(CreateInstanceRequest::new("Main", "1.21.1").with_custom_id("inst-main"))?;

    let core_v1_bytes = b"core-mod-v1-bytes";
    let opt_v1_bytes = b"opt-mod-v1-bytes";
    let existing_lib_bytes = b"existing-lib-v1-bytes";

    let mods_dir = inst.instance_dir.join("mods");
    fs::create_dir_all(&mods_dir)?;
    fs::write(mods_dir.join("core-mod-1.0.jar"), core_v1_bytes)?;
    fs::write(mods_dir.join("opt-mod-1.0.jar.disabled"), opt_v1_bytes)?;
    fs::write(mods_dir.join("existing-lib-1.0.jar"), existing_lib_bytes)?;
    mgr.sync_instance("inst-main")?;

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

    let snapshot = mgr.create_instance_snapshot("inst-main", SnapshotReason::BatchUpdate)?;
    assert_eq!(snapshot.resource_count, 3);

    let core_v2_bytes = b"core-mod-v2-bytes-updated";
    let opt_v2_bytes = b"opt-mod-v2-bytes-updated";
    let new_lib_bytes = b"new-required-lib-v1-bytes";

    let core_v2 = make_project_version(
        "ver-core-2",
        "proj-core",
        "core-mod-2.0.jar",
        format!("{}/cdn/core-mod-2.0.jar", server.uri()),
        core_v2_bytes,
        vec![
            required_dep("proj-new-lib", Some("ver-new-lib-1")),
            required_dep("proj-existing-lib", Some("ver-existing-1")),
        ],
        "1.21.1",
    );
    let opt_v2 = make_project_version(
        "ver-opt-2",
        "proj-opt",
        "opt-mod-2.0.jar",
        format!("{}/cdn/opt-mod-2.0.jar", server.uri()),
        opt_v2_bytes,
        vec![required_dep("proj-new-lib", Some("ver-new-lib-1"))],
        "1.21.1",
    );
    let new_lib_v1 = make_project_version(
        "ver-new-lib-1",
        "proj-new-lib",
        "new-lib-1.0.jar",
        format!("{}/cdn/new-lib-1.0.jar", server.uri()),
        new_lib_bytes,
        vec![],
        "1.21.1",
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

    let installed_dependencies = installer
        .install_update_dependencies("inst-main", &dep_plan, CancellationToken::new())
        .await?;
    assert_eq!(installed_dependencies.len(), 1);
    assert_eq!(installed_dependencies[0].project_id, "proj-new-lib");

    let mut updated = Vec::with_capacity(candidates.len());
    for candidate in &candidates {
        updated.push(
            installer
                .apply_update(candidate, CancellationToken::new())
                .await?,
        );
    }
    assert_eq!(updated.len(), 2);

    assert!(!mods_dir.join("core-mod-1.0.jar").exists());
    assert!(!mods_dir.join("opt-mod-1.0.jar.disabled").exists());
    assert!(mods_dir.join("core-mod-2.0.jar").is_file());
    assert!(mods_dir.join("opt-mod-2.0.jar.disabled").is_file());
    assert!(mods_dir.join("new-lib-1.0.jar").is_file());
    assert!(mods_dir.join("existing-lib-1.0.jar").is_file());

    let rollback = mgr.rollback_instance_snapshot("inst-main", &snapshot.id)?;
    assert_eq!(rollback.snapshot_id, snapshot.id);
    assert_eq!(rollback.removed, 3);
    assert_eq!(rollback.restored, 2);
    assert_eq!(rollback.unchanged, 1);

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

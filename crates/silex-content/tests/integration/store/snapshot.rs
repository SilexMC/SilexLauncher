//! 实例快照、滚动淘汰、GC 保护与缺失 CAS blob 回滚保护测试。

use std::error::Error;
use std::fs;

use silex_content::error::ContentError;
use silex_content::store::{
    DEFAULT_MAX_SNAPSHOTS_PER_INSTANCE, ResourceManager, SnapshotReason, compute_hashes_from_bytes,
    set_readonly,
};
use silex_core::instance::CreateInstanceRequest;

use crate::integration::common::TempDirGuard;

type TestResult = Result<(), Box<dyn Error>>;

#[test]
fn snapshot_rolling_retention_and_gc_protection_work_end_to_end() -> TestResult {
    let tmp = TempDirGuard::new("gc-retention");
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
    let tmp = TempDirGuard::new("missing-blob");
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

//! SQLite 资源索引库迁移、幂等 upsert、检索、引用计数、孤儿查询与并发读写安全测试。

use std::error::Error;
use std::thread;

use crate::store::{
    BlobSearchQuery, IndexedBlob, InstanceResourceRef, LinkMode, ResourceIndex, ResourceKind,
    ResourceMetadata, SCHEMA_VERSION, compute_hashes_from_bytes,
};
use silex_core::config::StorageLayout;

use crate::test_common::TempDirGuard;

type TestResult = Result<(), Box<dyn Error>>;

fn sample_blob(seed: &[u8], kind: ResourceKind, name: &str, mod_id: Option<&str>) -> IndexedBlob {
    let hashes = compute_hashes_from_bytes(seed);
    IndexedBlob {
        hashes,
        metadata: ResourceMetadata {
            kind,
            id: mod_id.map(str::to_owned),
            name: name.to_owned(),
            version: Some("1.0.0".to_owned()),
            description: Some(format!("Description for {name}")),
            authors: vec!["SilexAuthor".to_owned()],
            loader: (kind == ResourceKind::Mod).then(|| "fabric".to_owned()),
            icon_path: None,
            pack_format: None,
        },
        modrinth_project_id: None,
        modrinth_version_id: None,
        created_at: 1_700_000_000,
        updated_at: 1_700_000_000,
    }
}

#[test]
fn migration_upsert_search_and_reference_counting_work_in_memory() -> TestResult {
    let index = ResourceIndex::open_in_memory()?;
    assert_eq!(index.schema_version()?, SCHEMA_VERSION);

    let mut sodium = sample_blob(b"sodium-v1", ResourceKind::Mod, "Sodium", Some("sodium"));
    sodium.modrinth_project_id = Some("AANobbMI".to_owned());
    sodium.modrinth_version_id = Some("ver-0.6.0".to_owned());
    index.upsert_blob(&sodium)?;

    // 幂等 upsert 更新元数据时若未传 Modrinth 缓存，应保留原有缓存字段
    let mut sodium_rescan = sodium.clone();
    sodium_rescan.metadata.version = Some("0.6.1".to_owned());
    sodium_rescan.modrinth_project_id = None;
    sodium_rescan.modrinth_version_id = None;
    index.upsert_blob(&sodium_rescan)?;

    let fetched = index
        .get_blob_by_sha256(&sodium.hashes.sha256)?
        .ok_or("sodium must exist")?;
    assert_eq!(fetched.metadata.version.as_deref(), Some("0.6.1"));
    assert_eq!(fetched.modrinth_project_id.as_deref(), Some("AANobbMI"));
    assert_eq!(fetched.modrinth_version_id.as_deref(), Some("ver-0.6.0"));

    // 按 SHA-512 精确反查
    let by_sha512 = index
        .get_blob_by_sha512(&sodium.hashes.sha512)?
        .ok_or("sha512 lookup must hit")?;
    assert_eq!(by_sha512.hashes.sha256, sodium.hashes.sha256);

    // 再写入一个光影包，测试类型与关键词检索
    let shader = sample_blob(b"bsl-shader", ResourceKind::ShaderPack, "BSL Shaders", None);
    index.upsert_blob(&shader)?;

    let mod_hits = index.search_blobs(&BlobSearchQuery {
        kind: Some(ResourceKind::Mod),
        keyword: Some("sod".to_owned()),
        limit: Some(10),
    })?;
    assert_eq!(mod_hits.len(), 1);
    assert_eq!(mod_hits[0].metadata.name, "Sodium");

    // 登记两个实例对 Sodium 的引用，BSL 保持未引用（孤儿）
    for inst in ["inst-a", "inst-b"] {
        index.upsert_instance_resource(&InstanceResourceRef {
            instance_id: inst.to_owned(),
            relative_path: "mods\\sodium.jar".to_owned(),
            blob_sha256: sodium.hashes.sha256.clone(),
            kind: ResourceKind::Mod,
            enabled: true,
            link_mode: LinkMode::HardLink,
            updated_at: 1_700_000_100,
        })?;
    }

    assert_eq!(index.blob_reference_count(&sodium.hashes.sha256)?, 2);
    assert_eq!(index.blob_reference_count(&shader.hashes.sha256)?, 0);

    let inst_a_mods = index.list_instance_resources("inst-a", Some(ResourceKind::Mod))?;
    assert_eq!(inst_a_mods.len(), 1);
    assert_eq!(inst_a_mods[0].relative_path, "mods/sodium.jar");

    let referenced = index.list_referenced_sha256()?;
    assert!(referenced.contains(&sodium.hashes.sha256));
    assert!(!referenced.contains(&shader.hashes.sha256));

    let orphans = index.list_orphan_blobs()?;
    assert_eq!(orphans.len(), 1);
    assert_eq!(orphans[0].hashes.sha256, shader.hashes.sha256);

    // 解除引用后删除孤儿记录
    assert!(index.remove_instance_resource("inst-a", "mods/sodium.jar")?);
    assert_eq!(index.blob_reference_count(&sodium.hashes.sha256)?, 1);
    assert_eq!(
        index.delete_blobs(std::slice::from_ref(&shader.hashes.sha256))?,
        1
    );
    assert!(index.get_blob_by_sha256(&shader.hashes.sha256)?.is_none());
    Ok(())
}

#[test]
fn concurrent_file_based_wal_reads_and_writes_succeed() -> TestResult {
    let guard = TempDirGuard::new("index-concurrent");
    let layout = StorageLayout::new(guard.path());
    let primary = ResourceIndex::from_layout(&layout)?;
    assert!(layout.resources_index_db().is_file());

    let db_path = layout.resources_index_db();
    let mut handles = Vec::new();

    for worker in 0..4usize {
        let path_clone = db_path.clone();
        handles.push(thread::spawn(move || -> Result<(), String> {
            let idx = ResourceIndex::open(&path_clone).map_err(|e| e.to_string())?;
            for i in 0..10usize {
                let seed = format!("worker-{worker}-item-{i}");
                let blob = sample_blob(
                    seed.as_bytes(),
                    ResourceKind::Mod,
                    &seed,
                    Some(&format!("mod_{worker}_{i}")),
                );
                idx.upsert_blob(&blob).map_err(|e| e.to_string())?;
                idx.upsert_instance_resource(&InstanceResourceRef {
                    instance_id: format!("inst-{worker}"),
                    relative_path: format!("mods/{seed}.jar"),
                    blob_sha256: blob.hashes.sha256,
                    kind: ResourceKind::Mod,
                    enabled: true,
                    link_mode: LinkMode::HardLink,
                    updated_at: 1_700_000_200,
                })
                .map_err(|e| e.to_string())?;
            }
            let _ = idx
                .search_blobs(&BlobSearchQuery::default())
                .map_err(|e| e.to_string())?;
            Ok(())
        }));
    }

    for handle in handles {
        let result = handle.join().map_err(|_| "worker thread panicked")?;
        result.map_err(|msg| format!("worker failed: {msg}"))?;
    }

    let all = primary.search_blobs(&BlobSearchQuery::default())?;
    assert_eq!(all.len(), 40);
    assert_eq!(primary.list_referenced_sha256()?.len(), 40);
    assert!(primary.list_orphan_blobs()?.is_empty());
    Ok(())
}

#[test]
fn upsert_instance_resources_batch_writes_and_updates_atomically() -> TestResult {
    let index = ResourceIndex::open_in_memory()?;

    // 空切片直接返回且不出错
    index.upsert_instance_resources_batch(&[])?;

    let blob_a = sample_blob(b"batch-a", ResourceKind::Mod, "BatchA", Some("batch_a"));
    let blob_b = sample_blob(b"batch-b", ResourceKind::ResourcePack, "BatchB", None);
    index.upsert_blob(&blob_a)?;
    index.upsert_blob(&blob_b)?;

    let initial = vec![
        InstanceResourceRef {
            instance_id: "inst-batch".to_owned(),
            relative_path: "mods\\a.jar".to_owned(),
            blob_sha256: blob_a.hashes.sha256.clone(),
            kind: ResourceKind::Mod,
            enabled: true,
            link_mode: LinkMode::HardLink,
            updated_at: 1_700_000_001,
        },
        InstanceResourceRef {
            instance_id: "inst-batch".to_owned(),
            relative_path: "resourcepacks/b.zip".to_owned(),
            blob_sha256: blob_b.hashes.sha256,
            kind: ResourceKind::ResourcePack,
            enabled: false,
            link_mode: LinkMode::CopiedFallback,
            updated_at: 0,
        },
    ];
    index.upsert_instance_resources_batch(&initial)?;

    let rows = index.list_instance_resources("inst-batch", None)?;
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].relative_path, "mods/a.jar");
    assert!(rows[0].enabled);
    assert_eq!(rows[0].updated_at, 1_700_000_001);
    assert_eq!(rows[1].relative_path, "resourcepacks/b.zip");
    assert!(!rows[1].enabled);
    assert!(rows[1].updated_at > 0);

    // 冲突记录通过批量接口幂等覆盖更新
    let updated = vec![InstanceResourceRef {
        instance_id: "inst-batch".to_owned(),
        relative_path: "mods/a.jar".to_owned(),
        blob_sha256: blob_a.hashes.sha256,
        kind: ResourceKind::Mod,
        enabled: false,
        link_mode: LinkMode::HardLink,
        updated_at: 1_700_000_999,
    }];
    index.upsert_instance_resources_batch(&updated)?;

    let after = index.list_instance_resources("inst-batch", Some(ResourceKind::Mod))?;
    assert_eq!(after.len(), 1);
    assert!(!after[0].enabled);
    assert_eq!(after[0].updated_at, 1_700_000_999);
    Ok(())
}

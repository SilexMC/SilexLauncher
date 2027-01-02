//! `ResourceManager` 实例资源自动纳管、启停复用、硬链接秒复制、外部导入与 GC 闭环测试。

use std::fs;

use crate::store::{
    DuplicateInstanceRequest, ExternalLayoutKind, ImportExternalRequest, LinkMode, ResourceKind,
    ResourceManager,
};
use silex_core::instance::CreateInstanceRequest;

use crate::test_common::{TempDirGuard, build_zip};

fn sample_fabric_mod_bytes(id: &str, name: &str, version: &str) -> Vec<u8> {
    let json = format!(
        r#"{{"schemaVersion":1,"id":"{id}","version":"{version}","name":"{name}","authors":["Silex"]}}"#
    );
    build_zip(&[("fabric.mod.json", json.as_bytes())])
}

fn sample_resource_pack_bytes(desc: &str) -> Vec<u8> {
    let json = format!(r#"{{"pack":{{"pack_format":34,"description":"{desc}"}}}}"#);
    build_zip(&[("pack.mcmeta", json.as_bytes())])
}

#[test]
fn sync_instance_auto_ingests_deduplicates_and_relinks() {
    let root = TempDirGuard::new("mgr-sync");
    let mgr = ResourceManager::from_root(root.path()).expect("open manager");

    let inst_a = mgr
        .instances()
        .create(CreateInstanceRequest::new("Alpha", "1.21.4").with_custom_id("alpha"))
        .expect("create alpha");
    let inst_b = mgr
        .instances()
        .create(CreateInstanceRequest::new("Beta", "1.21.4").with_custom_id("beta"))
        .expect("create beta");

    let mod_bytes = sample_fabric_mod_bytes("sodium", "Sodium", "0.6.0");
    let mod_a = inst_a.instance_dir.join("mods").join("sodium.jar");
    let mod_b = inst_b.instance_dir.join("mods").join("sodium-copy.jar");
    fs::write(&mod_a, &mod_bytes).expect("write mod a");
    fs::write(&mod_b, &mod_bytes).expect("write mod b");

    // 首次同步 A：新纳管并原地硬链接
    let report_a = mgr.sync_instance("alpha").expect("sync alpha");
    assert_eq!(report_a.scanned_files, 1);
    assert_eq!(report_a.ingested_new, 1);
    assert_eq!(report_a.deduplicated, 0);
    assert_eq!(report_a.already_linked, 0);

    // 再次同步 A：幂等识别为已链接
    let report_a2 = mgr.sync_instance("alpha").expect("sync alpha again");
    assert_eq!(report_a2.already_linked, 1);
    assert_eq!(report_a2.ingested_new, 0);
    assert_eq!(report_a2.deduplicated, 0);

    // 同步 B：命中全局库去重，不重复占用新 blob
    let report_b = mgr.sync_instance("beta").expect("sync beta");
    assert_eq!(report_b.ingested_new, 0);
    assert_eq!(report_b.deduplicated, 1);

    let views_a = mgr
        .list_instance_resources("alpha", Some(ResourceKind::Mod))
        .expect("list alpha");
    let views_b = mgr
        .list_instance_resources("beta", Some(ResourceKind::Mod))
        .expect("list beta");
    assert_eq!(views_a.len(), 1);
    assert_eq!(views_b.len(), 1);
    assert_eq!(
        views_a[0].reference.blob_sha256,
        views_b[0].reference.blob_sha256
    );
    assert_eq!(views_a[0].reference.link_mode, LinkMode::HardLink);
    assert_eq!(
        views_a[0].blob.as_ref().map(|b| b.metadata.name.as_str()),
        Some("Sodium")
    );
    assert_eq!(
        mgr.index()
            .blob_reference_count(&views_a[0].reference.blob_sha256)
            .expect("ref count"),
        2
    );
}

#[test]
fn toggle_remove_and_reuse_from_global_store() {
    let root = TempDirGuard::new("mgr-ops");
    let mgr = ResourceManager::from_root(root.path()).expect("open manager");

    let inst = mgr
        .instances()
        .create(CreateInstanceRequest::new("Main", "1.21.4").with_custom_id("main"))
        .expect("create main");

    let mod_bytes = sample_fabric_mod_bytes("lithium", "Lithium", "0.14.0");
    let mod_path = inst.instance_dir.join("mods").join("lithium.jar");
    fs::write(&mod_path, &mod_bytes).expect("write mod");
    mgr.sync_instance("main").expect("sync");

    // 禁用 -> .disabled
    let disabled = mgr
        .set_resource_enabled("main", "mods/lithium.jar", false)
        .expect("disable");
    assert!(!disabled.enabled);
    assert_eq!(disabled.relative_path, "mods/lithium.jar.disabled");
    assert!(
        inst.instance_dir
            .join("mods/lithium.jar.disabled")
            .is_file()
    );

    // 重新启用
    let enabled = mgr
        .set_resource_enabled("main", "mods/lithium.jar.disabled", true)
        .expect("enable");
    assert!(enabled.enabled);
    assert_eq!(enabled.relative_path, "mods/lithium.jar");
    assert!(mod_path.is_file());

    let sha256 = enabled.blob_sha256;

    // 移除实例引用但保留底层 blob（未执行 GC 前可从全局库复用）
    assert!(
        mgr.remove_resource("main", "mods/lithium.jar")
            .expect("remove")
    );
    assert!(!mod_path.exists());
    assert!(mgr.blobs().contains(&sha256).expect("blob exists"));

    // 从全局库一键复用回实例
    let reused = mgr
        .install_from_blob("main", &sha256, "lithium-reused.jar", ResourceKind::Mod)
        .expect("reuse");
    assert_eq!(reused.relative_path, "mods/lithium-reused.jar");
    assert_eq!(reused.link_mode, LinkMode::HardLink);
    assert!(inst.instance_dir.join("mods/lithium-reused.jar").is_file());
}

#[test]
fn duplicate_instance_shares_blobs_and_isolates_exclusive_config() {
    let root = TempDirGuard::new("mgr-dup");
    let mgr = ResourceManager::from_root(root.path()).expect("open manager");

    let src = mgr
        .instances()
        .create(CreateInstanceRequest::new("Origin", "1.21.4").with_custom_id("origin"))
        .expect("create origin");

    fs::write(
        src.instance_dir.join("mods").join("iris.jar"),
        sample_fabric_mod_bytes("iris", "Iris Shaders", "1.8.0"),
    )
    .expect("write mod");
    fs::write(src.instance_dir.join("options.txt"), "fov:90\n").expect("write options");
    fs::write(
        src.instance_dir.join("config").join("iris.properties"),
        "enable=true\n",
    )
    .expect("write config");
    fs::create_dir_all(src.instance_dir.join("saves").join("world1")).expect("create save");
    fs::write(
        src.instance_dir
            .join("saves")
            .join("world1")
            .join("level.dat"),
        b"save-data",
    )
    .expect("write save");

    let mut dup_req = DuplicateInstanceRequest::new("Clone").with_saves(false);
    dup_req.custom_id = Some("clone".to_owned());
    let dup = mgr
        .duplicate_instance("origin", dup_req)
        .expect("duplicate");

    assert_eq!(dup.linked_resources, 1);
    assert_eq!(dup.copied_fallback_resources, 0);
    assert!(dup.copied_exclusive_files >= 2);
    assert!(
        dup.instance
            .instance_dir
            .join("mods")
            .join("iris.jar")
            .is_file()
    );
    assert!(
        dup.instance
            .instance_dir
            .join("config")
            .join("iris.properties")
            .is_file()
    );
    assert!(
        !dup.instance
            .instance_dir
            .join("saves")
            .join("world1")
            .exists()
    );

    // 修改克隆体的独占配置不影响源实例
    fs::write(dup.instance.instance_dir.join("options.txt"), "fov:110\n").expect("edit clone");
    let src_opts = fs::read_to_string(src.instance_dir.join("options.txt")).expect("read src");
    assert_eq!(src_opts, "fov:90\n");
}

#[test]
fn sync_fast_path_preserves_index_and_batch_duplicate_links_all_resources() {
    let root = TempDirGuard::new("mgr-fast-dup");
    let mgr = ResourceManager::from_root(root.path()).expect("open manager");

    let src = mgr
        .instances()
        .create(CreateInstanceRequest::new("PackSrc", "1.21.4").with_custom_id("pack-src"))
        .expect("create src");

    for i in 0..5usize {
        fs::write(
            src.instance_dir.join("mods").join(format!("mod-{i}.jar")),
            sample_fabric_mod_bytes(&format!("mod_{i}"), &format!("Mod {i}"), "1.0.0"),
        )
        .expect("write mod");
    }
    fs::write(
        src.instance_dir.join("resourcepacks").join("pack-0.zip"),
        sample_resource_pack_bytes("Pack 0"),
    )
    .expect("write pack");

    // 首次同步全部入库
    let first = mgr.sync_instance("pack-src").expect("first sync");
    assert_eq!(first.ingested_new, 6);
    assert_eq!(first.already_linked, 0);

    // 写入固定 updated_at 哨兵，验证二次同步命中快速路径时不会执行冗余写库
    let before_refs = mgr
        .index()
        .list_instance_resources("pack-src", None)
        .expect("list before");
    assert_eq!(before_refs.len(), 6);
    let pinned: Vec<_> = before_refs
        .into_iter()
        .map(|mut r| {
            r.updated_at = 1_700_000_123;
            r
        })
        .collect();
    mgr.index()
        .upsert_instance_resources_batch(&pinned)
        .expect("pin updated_at");

    let second = mgr.sync_instance("pack-src").expect("second sync");
    assert_eq!(second.already_linked, 6);
    assert_eq!(second.ingested_new, 0);
    assert_eq!(second.deduplicated, 0);

    let after_refs = mgr
        .index()
        .list_instance_resources("pack-src", None)
        .expect("list after");
    assert!(after_refs.iter().all(|r| r.updated_at == 1_700_000_123));

    // 硬链接复制实例应批量写入全部 6 条索引引用且复用底层 blob
    let mut dup_req = DuplicateInstanceRequest::new("PackClone").with_saves(false);
    dup_req.custom_id = Some("pack-clone".to_owned());
    let dup = mgr
        .duplicate_instance("pack-src", dup_req)
        .expect("duplicate");
    assert_eq!(dup.linked_resources, 6);
    assert_eq!(dup.copied_fallback_resources, 0);

    let clone_refs = mgr
        .index()
        .list_instance_resources("pack-clone", None)
        .expect("list clone");
    assert_eq!(clone_refs.len(), 6);
    for r in &clone_refs {
        assert_eq!(r.link_mode, LinkMode::HardLink);
        assert_eq!(
            mgr.index()
                .blob_reference_count(&r.blob_sha256)
                .expect("ref count"),
            2
        );
    }
}

#[test]
fn import_external_minecraft_and_gc_closure() {
    let root = TempDirGuard::new("mgr-import");
    let external = TempDirGuard::new("ext-mc");
    let mgr = ResourceManager::from_root(root.path()).expect("open manager");

    // 构造模拟 .minecraft 目录
    fs::create_dir_all(external.path().join("versions")).expect("versions");
    fs::create_dir_all(external.path().join("assets")).expect("assets");
    fs::create_dir_all(external.path().join("mods")).expect("mods");
    fs::create_dir_all(external.path().join("resourcepacks")).expect("resourcepacks");
    fs::create_dir_all(external.path().join("config")).expect("config");
    fs::create_dir_all(external.path().join("logs")).expect("logs");
    fs::create_dir_all(external.path().join("saves").join("survival")).expect("saves");

    fs::write(
        external.path().join("mods").join("jei.jar"),
        sample_fabric_mod_bytes("jei", "Just Enough Items", "19.0"),
    )
    .expect("write jei");
    fs::write(
        external.path().join("resourcepacks").join("faithful.zip"),
        sample_resource_pack_bytes("Faithful"),
    )
    .expect("write pack");
    fs::write(
        external.path().join("config").join("jei.ini"),
        "cheat=false\n",
    )
    .expect("config");
    fs::write(external.path().join("logs").join("latest.log"), "old log").expect("log");
    fs::write(
        external
            .path()
            .join("saves")
            .join("survival")
            .join("level.dat"),
        b"nbt",
    )
    .expect("save");

    let mut import_req =
        ImportExternalRequest::new(external.path(), "Imported MC", "1.21.4").with_saves(true);
    import_req.custom_id = Some("imported".to_owned());
    let report = mgr
        .import_external_instance(import_req)
        .expect("import external");

    assert_eq!(
        report.detected_layout,
        ExternalLayoutKind::StandardMinecraft
    );
    assert_eq!(report.ingested_new, 2);
    assert_eq!(report.deduplicated, 0);
    assert!(
        report
            .instance
            .instance_dir
            .join("saves")
            .join("survival")
            .join("level.dat")
            .is_file()
    );
    assert!(
        !report
            .instance
            .instance_dir
            .join("logs")
            .join("latest.log")
            .exists()
    );
    assert!(!report.instance.instance_dir.join("versions").exists());

    // 在用状态下 GC 不应误删任何 blob
    let gc_active = mgr.collect_garbage().expect("gc active");
    assert_eq!(gc_active.removed_blobs, 0);
    assert_eq!(gc_active.skipped_in_use, 2);

    // 安全删除整个实例（含 Windows 只读硬链接），随后 GC 应回收全部 2 个孤儿 blob 并清理索引
    mgr.remove_instance("imported").expect("remove instance");
    let gc_after = mgr.collect_garbage().expect("gc after remove");
    assert_eq!(gc_after.removed_blobs, 2);
    assert!(gc_after.freed_bytes > 0);
    assert!(mgr.index().list_orphan_blobs().expect("orphans").is_empty());
}

#[test]
fn rejects_windows_drive_and_traversal_paths() {
    let root = TempDirGuard::new("mgr-sec");
    let mgr = ResourceManager::from_root(root.path()).expect("open manager");
    mgr.instances()
        .create(CreateInstanceRequest::new("Sec", "1.21.4").with_custom_id("sec"))
        .expect("create sec");

    let stored = mgr.blobs().put_bytes(b"hello-sec").expect("put blob");

    for bad_rel in [
        "C:/Windows/System32/cmd.exe",
        "C:evil.jar",
        "../outside.jar",
        "mods/../../outside.jar",
        "mods/foo.jar:ads",
    ] {
        assert!(
            mgr.remove_resource("sec", bad_rel).is_err(),
            "expected error for relative path: {bad_rel}"
        );
    }

    for bad_name in [
        "C:evil.jar",
        "../evil.jar",
        "sub/evil.jar",
        "mod.jar:stream",
    ] {
        assert!(
            mgr.install_from_blob("sec", &stored.hashes.sha256, bad_name, ResourceKind::Mod)
                .is_err(),
            "expected error for file name: {bad_name}"
        );
    }
}

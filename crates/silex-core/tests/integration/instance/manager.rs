//! 方案 A 独立实例清单与 `InstanceManager` 实盘单元测试。

use std::fs;
use std::path::{Path, PathBuf};

use silex_core::error::{CoreError, Result};
use silex_core::instance::{
    CreateInstanceRequest, INSTANCE_MANIFEST_FILE_NAME, InstanceConfig, InstanceManager,
    InstanceManifest, LoaderKind, LoaderSpec,
};
use uuid::Uuid;

fn io_err(path: &Path, source: std::io::Error) -> CoreError {
    CoreError::Io {
        path: path.to_path_buf(),
        source,
    }
}

struct TempDirGuard(PathBuf);

impl TempDirGuard {
    fn new(prefix: &str) -> Result<Self> {
        let dir = std::env::temp_dir().join(format!("silex-{prefix}-{}", Uuid::new_v4()));
        fs::create_dir_all(&dir).map_err(|source| io_err(&dir, source))?;
        Ok(Self(dir))
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn instance_manager_crud_and_rename_keeps_directory_stable() -> Result<()> {
    let guard = TempDirGuard::new("inst-mgr-crud")?;
    let mgr = InstanceManager::from_root(guard.path());

    // 空目录返回空列表
    let empty = mgr.list()?;
    assert!(empty.instances.is_empty());
    assert!(empty.skipped.is_empty());

    // 创建带 Fabric Loader 的实例
    let created = mgr.create(
        CreateInstanceRequest::new("Survival 1.21.4", "1.21.4")
            .with_loader(LoaderSpec::new(LoaderKind::Fabric, "0.16.10")),
    )?;
    assert_eq!(created.manifest.name, "Survival 1.21.4");
    assert_eq!(created.manifest.mc_version, "1.21.4");
    assert_eq!(created.manifest.loader.kind, LoaderKind::Fabric);
    assert!(created.mods_dir().is_dir());
    assert!(created.saves_dir().is_dir());
    assert!(created.config_dir().is_dir());
    assert!(created.manifest_path().is_file());

    let original_id = created.manifest.id.clone();
    let original_dir = created.instance_dir.clone();

    // 改显示名不动目录与 ID
    let renamed = mgr.rename(&original_id, "生存养老服")?;
    assert_eq!(renamed.manifest.id, original_id);
    assert_eq!(renamed.manifest.name, "生存养老服");
    assert_eq!(renamed.instance_dir, original_dir);
    assert!(original_dir.is_dir());

    // 更新覆写配置
    let updated = mgr.update_overrides(
        &original_id,
        InstanceConfig {
            min_memory_mb: Some(1024),
            max_memory_mb: Some(4096),
            ..InstanceConfig::default()
        },
    )?;
    assert_eq!(updated.manifest.overrides.min_memory_mb, Some(1024));
    assert_eq!(updated.manifest.overrides.max_memory_mb, Some(4096));

    // 回写游玩时长
    let played = mgr.record_play_session(&original_id, 120, 1_700_000_500)?;
    assert_eq!(played.manifest.last_played_at, Some(1_700_000_500));
    assert_eq!(played.manifest.play_time_secs, 120);
    let played_again = mgr.record_play_session(&original_id, 30, 1_700_001_000)?;
    assert_eq!(played_again.manifest.play_time_secs, 150);

    // 删除实例
    mgr.remove(&original_id)?;
    assert!(!original_dir.exists());
    assert!(mgr.get(&original_id).is_err());
    Ok(())
}

#[test]
fn duplicate_display_names_allocate_distinct_ids_without_conflict() -> Result<()> {
    let guard = TempDirGuard::new("inst-mgr-dup-name")?;
    let mgr = InstanceManager::from_root(guard.path());

    let first = mgr.create(CreateInstanceRequest::new("我的原版世界", "1.21.4"))?;
    let second = mgr.create(CreateInstanceRequest::new("我的原版世界", "1.21.4"))?;
    let third = mgr.create(CreateInstanceRequest::new("My Pack", "1.20.1"))?;
    let fourth = mgr.create(CreateInstanceRequest::new("My Pack", "1.20.1"))?;

    assert_ne!(first.manifest.id, second.manifest.id);
    assert_ne!(first.instance_dir, second.instance_dir);
    assert_eq!(first.manifest.name, second.manifest.name);

    assert_ne!(third.manifest.id, fourth.manifest.id);
    assert_eq!(third.manifest.id, "my-pack");
    assert_eq!(fourth.manifest.id, "my-pack-2");

    let list = mgr.list()?;
    assert_eq!(list.instances.len(), 4);
    assert!(list.skipped.is_empty());
    Ok(())
}

#[test]
fn list_sorts_by_last_played_desc_and_skips_corrupted_manifests() -> Result<()> {
    let guard = TempDirGuard::new("inst-mgr-sort-skip")?;
    let mgr = InstanceManager::from_root(guard.path());

    let a = mgr.create(CreateInstanceRequest::new("Alpha", "1.20.1").with_custom_id("alpha"))?;
    let b = mgr.create(CreateInstanceRequest::new("Beta", "1.21.4").with_custom_id("beta"))?;
    let c = mgr.create(CreateInstanceRequest::new("Gamma", "1.19.4").with_custom_id("gamma"))?;

    mgr.record_play_session(&a.manifest.id, 60, 1_700_000_100)?;
    mgr.record_play_session(&c.manifest.id, 30, 1_700_000_900)?;

    // 制造两个异常目录：损坏的 instance.toml 与缺失 instance.toml
    let broken_dir = mgr.layout().instance_dir("broken-toml");
    fs::create_dir_all(&broken_dir).map_err(|s| io_err(&broken_dir, s))?;
    fs::write(
        broken_dir.join(INSTANCE_MANIFEST_FILE_NAME),
        "id = [broken toml",
    )
    .map_err(|s| io_err(&broken_dir, s))?;

    let missing_dir = mgr.layout().instance_dir("missing-manifest");
    fs::create_dir_all(&missing_dir).map_err(|s| io_err(&missing_dir, s))?;

    let report = mgr.list()?;
    let ids: Vec<&str> = report
        .instances
        .iter()
        .map(|r| r.manifest.id.as_str())
        .collect();
    assert_eq!(ids, vec![c.manifest.id, a.manifest.id, b.manifest.id]);

    let skipped_names: Vec<&str> = report.skipped.iter().map(|s| s.dir_name.as_str()).collect();
    assert_eq!(skipped_names, vec!["broken-toml", "missing-manifest"]);
    Ok(())
}

#[test]
fn rejects_path_traversal_and_invalid_manifest_fields() -> Result<()> {
    let guard = TempDirGuard::new("inst-mgr-sec")?;
    let mgr = InstanceManager::from_root(guard.path());

    for bad_id in ["", "   ", ".", "..", "../escape", "a/b", "a\\b"] {
        assert!(mgr.get(bad_id).is_err());
        assert!(mgr.rename(bad_id, "Valid").is_err());
        assert!(mgr.remove(bad_id).is_err());
    }

    // 非原版 Loader 缺少版本应拒绝
    let bad_manifest = InstanceManifest {
        id: "bad-loader".to_owned(),
        name: "Bad".to_owned(),
        mc_version: "1.21.4".to_owned(),
        loader: LoaderSpec {
            kind: LoaderKind::NeoForge,
            version: None,
            version_id: None,
        },
        icon_path: None,
        created_at: 1,
        last_played_at: None,
        play_time_secs: 0,
        overrides: InstanceConfig::default(),
    };
    assert!(bad_manifest.validate().is_err());
    Ok(())
}

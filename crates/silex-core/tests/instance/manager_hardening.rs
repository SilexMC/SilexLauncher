//! `InstanceManager` 并发安全、清单一致性、Windows 保留名与内存边界回归测试。

use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::{Arc, Barrier};
use std::thread;

use silex_core::config::{InstanceIsolationOverride, IsolationPolicy};
use silex_core::error::{CoreError, Result};
use silex_core::instance::{
    CreateInstanceRequest, DEFAULT_MAX_MEMORY_MB, DEFAULT_MIN_MEMORY_MB, InstanceConfig,
    InstanceManager, InstanceManifest, LoaderSpec, load_instance,
};
use silex_core::platform::config::StorageLayout;

use super::TempDirGuard;

#[test]
fn concurrent_create_with_same_custom_id_allows_only_one_winner() -> Result<()> {
    let guard = TempDirGuard::new("inst-race-custom")?;
    let layout = StorageLayout::new(guard.path());
    let threads = 8;
    let barrier = Arc::new(Barrier::new(threads));

    let mut handles = Vec::new();
    for _ in 0..threads {
        let layout_clone = layout.clone();
        let barrier_clone = Arc::clone(&barrier);
        handles.push(thread::spawn(move || {
            let mgr = InstanceManager::new(layout_clone);
            barrier_clone.wait();
            mgr.create(CreateInstanceRequest::new("Shared", "1.21.4").with_custom_id("same-id"))
        }));
    }

    let mut ok_count = 0usize;
    let mut err_count = 0usize;
    for handle in handles {
        match handle.join() {
            Ok(Ok(_)) => ok_count += 1,
            Ok(Err(CoreError::InvalidConfig { .. })) => err_count += 1,
            Ok(Err(other)) => return Err(other),
            Err(_) => {
                return Err(CoreError::InvalidConfig {
                    detail: "worker thread panicked".to_owned(),
                });
            }
        }
    }

    assert_eq!(ok_count, 1);
    assert_eq!(err_count, threads - 1);
    Ok(())
}

#[test]
fn concurrent_auto_id_create_allocates_distinct_ids_for_all_threads() -> Result<()> {
    let guard = TempDirGuard::new("inst-race-auto")?;
    let layout = StorageLayout::new(guard.path());
    let threads = 8;
    let barrier = Arc::new(Barrier::new(threads));

    let mut handles = Vec::new();
    for _ in 0..threads {
        let layout_clone = layout.clone();
        let barrier_clone = Arc::clone(&barrier);
        handles.push(thread::spawn(move || {
            let mgr = InstanceManager::new(layout_clone);
            barrier_clone.wait();
            mgr.create(CreateInstanceRequest::new("Same Pack Name", "1.21.4"))
        }));
    }

    let mut ids = HashSet::new();
    for handle in handles {
        let record = handle.join().map_err(|_| CoreError::InvalidConfig {
            detail: "worker thread panicked".to_owned(),
        })??;
        assert!(ids.insert(record.manifest.id), "duplicate instance id");
    }

    assert_eq!(ids.len(), threads);
    let list = InstanceManager::new(layout).list()?;
    assert_eq!(list.instances.len(), threads);
    Ok(())
}

#[test]
fn concurrent_updates_across_separate_managers_lose_no_writes() -> Result<()> {
    let guard = TempDirGuard::new("inst-race-rw")?;
    let layout = StorageLayout::new(guard.path());
    let mgr = InstanceManager::new(layout.clone());
    let created = mgr.create(CreateInstanceRequest::new("Initial", "1.21.4"))?;
    let id = created.manifest.id;

    let play_threads = 6u64;
    let rounds_per_thread = 10u64;
    let barrier = Arc::new(Barrier::new((play_threads + 2) as usize));
    let mut handles = Vec::new();

    for t in 0..play_threads {
        let layout_clone = layout.clone();
        let id_clone = id.clone();
        let barrier_clone = Arc::clone(&barrier);
        handles.push(thread::spawn(move || -> Result<()> {
            let local_mgr = InstanceManager::new(layout_clone);
            barrier_clone.wait();
            for r in 0..rounds_per_thread {
                local_mgr.record_play_session(&id_clone, 5, 1_700_000_000 + t * 100 + r)?;
            }
            Ok(())
        }));
    }

    {
        let layout_clone = layout.clone();
        let id_clone = id.clone();
        let barrier_clone = Arc::clone(&barrier);
        handles.push(thread::spawn(move || -> Result<()> {
            let local_mgr = InstanceManager::new(layout_clone);
            barrier_clone.wait();
            for _ in 0..10 {
                local_mgr.rename(&id_clone, "Final Name")?;
            }
            Ok(())
        }));
    }

    {
        let layout_clone = layout.clone();
        let id_clone = id.clone();
        let barrier_clone = Arc::clone(&barrier);
        handles.push(thread::spawn(move || -> Result<()> {
            let local_mgr = InstanceManager::new(layout_clone);
            barrier_clone.wait();
            let cfg = InstanceConfig {
                min_memory_mb: Some(1024),
                max_memory_mb: Some(4096),
                ..InstanceConfig::default()
            };
            for _ in 0..10 {
                local_mgr.update_overrides(&id_clone, cfg.clone())?;
            }
            Ok(())
        }));
    }

    for handle in handles {
        handle.join().map_err(|_| CoreError::InvalidConfig {
            detail: "worker thread panicked".to_owned(),
        })??;
    }

    let final_record = mgr.get(&id)?;
    assert_eq!(
        final_record.manifest.play_time_secs,
        play_threads * rounds_per_thread * 5
    );
    assert_eq!(final_record.manifest.name, "Final Name");
    assert_eq!(final_record.manifest.overrides.min_memory_mb, Some(1024));
    assert_eq!(final_record.manifest.overrides.max_memory_mb, Some(4096));
    Ok(())
}

#[test]
fn list_and_get_align_manifest_id_with_directory_name() -> Result<()> {
    let guard = TempDirGuard::new("inst-id-parity")?;
    let mgr = InstanceManager::from_root(guard.path());

    let dir = mgr.layout().instance_dir("actual-dir");
    let manifest = InstanceManifest {
        id: "stale-manifest-id".to_owned(),
        name: "Moved".to_owned(),
        mc_version: "1.21.4".to_owned(),
        loader: LoaderSpec::vanilla(),
        icon_path: None,
        created_at: 1,
        last_played_at: None,
        play_time_secs: 0,
        overrides: InstanceConfig::default(),
    };
    manifest.save_to_dir(&dir)?;

    let from_get = mgr.get("actual-dir")?;
    let from_list = mgr.list()?;
    assert_eq!(from_list.instances.len(), 1);
    assert_eq!(from_get.manifest.id, "actual-dir");
    assert_eq!(from_list.instances[0].manifest.id, "actual-dir");
    Ok(())
}

#[test]
fn rejects_windows_reserved_names_and_sanitizes_auto_slug() -> Result<()> {
    let guard = TempDirGuard::new("inst-reserved")?;
    let mgr = InstanceManager::from_root(guard.path());

    for bad in ["CON", "NUL.toml", "aux", "1.21.4."] {
        assert!(
            matches!(
                mgr.create(CreateInstanceRequest::new("Test", "1.21.4").with_custom_id(bad)),
                Err(CoreError::InvalidConfig { .. })
            ),
            "expected custom_id rejection for {bad:?}"
        );
        assert!(
            matches!(mgr.get(bad), Err(CoreError::InvalidConfig { .. })),
            "expected get rejection for {bad:?}"
        );
        assert!(
            matches!(
                load_instance(guard.path(), bad, IsolationPolicy::Isolated),
                Err(CoreError::InvalidConfig { .. })
            ),
            "expected load_instance rejection for {bad:?}"
        );
    }

    let created = mgr.create(CreateInstanceRequest::new("CON", "1.21.4"))?;
    assert_ne!(created.manifest.id.to_ascii_lowercase(), "con");
    assert!(created.manifest.id.starts_with("inst-"));
    assert_eq!(mgr.get(&created.manifest.id)?.manifest.name, "CON");
    Ok(())
}

#[test]
fn resolve_memory_bounds_and_resolve_for_instance_clamp_correctly() -> Result<()> {
    let neither = InstanceConfig::default();
    assert_eq!(
        neither.resolve_memory_bounds(),
        (DEFAULT_MIN_MEMORY_MB, DEFAULT_MAX_MEMORY_MB)
    );
    let game_dir = PathBuf::from("instances/demo");
    let resolved_default = neither.resolve_for_instance(game_dir.clone())?;
    assert!(resolved_default.isolated);
    assert_eq!(resolved_default.game_dir, game_dir);
    assert_eq!(resolved_default.min_memory_mb, DEFAULT_MIN_MEMORY_MB);
    assert_eq!(resolved_default.max_memory_mb, DEFAULT_MAX_MEMORY_MB);

    let high_min = InstanceConfig {
        min_memory_mb: Some(DEFAULT_MAX_MEMORY_MB + 1024),
        ..InstanceConfig::default()
    };
    assert_eq!(
        high_min.resolve_memory_bounds(),
        (DEFAULT_MAX_MEMORY_MB + 1024, DEFAULT_MAX_MEMORY_MB + 1024)
    );

    let low_max = InstanceConfig {
        max_memory_mb: Some(DEFAULT_MIN_MEMORY_MB / 2),
        ..InstanceConfig::default()
    };
    assert_eq!(
        low_max.resolve_memory_bounds(),
        (DEFAULT_MIN_MEMORY_MB / 2, DEFAULT_MIN_MEMORY_MB / 2)
    );

    let both = InstanceConfig {
        min_memory_mb: Some(1024),
        max_memory_mb: Some(3072),
        custom_jvm_args: vec!["-XX:+UseG1GC".to_owned()],
        ..InstanceConfig::default()
    };
    assert_eq!(both.resolve_memory_bounds(), (1024, 3072));
    let resolved_both = both.resolve_for_instance(game_dir)?;
    assert_eq!(resolved_both.min_memory_mb, 1024);
    assert_eq!(resolved_both.max_memory_mb, 3072);
    assert_eq!(resolved_both.custom_jvm_args, vec!["-XX:+UseG1GC"]);
    Ok(())
}

#[test]
fn plan_a_instance_manifest_omits_isolation_on_save_and_reads_legacy() -> Result<()> {
    let guard = TempDirGuard::new("inst-plan-a-iso")?;
    let dir = guard.path().join("demo");

    for legacy_override in [
        InstanceIsolationOverride::Inherit,
        InstanceIsolationOverride::ForceIsolated,
        InstanceIsolationOverride::ForceShared,
    ] {
        let manifest = InstanceManifest {
            id: "demo".to_owned(),
            name: "Demo".to_owned(),
            mc_version: "1.21.4".to_owned(),
            loader: LoaderSpec::vanilla(),
            icon_path: None,
            created_at: 1,
            last_played_at: None,
            play_time_secs: 0,
            overrides: InstanceConfig {
                isolation: legacy_override,
                min_memory_mb: Some(1024),
                ..InstanceConfig::default()
            },
        };
        let path = manifest.save_to_dir(&dir)?;
        let raw = std::fs::read_to_string(&path).map_err(|source| CoreError::Io {
            path: path.clone(),
            source,
        })?;
        assert!(
            !raw.contains("isolation"),
            "plan A instance.toml must omit isolation key, got:\n{raw}"
        );
    }

    let legacy_toml = r#"
id = "demo"
name = "Demo"
mc_version = "1.21.4"
created_at = 1

[overrides]
isolation = "force_shared"
min_memory_mb = 2048
"#;
    let parsed = InstanceManifest::from_toml_str(legacy_toml)?;
    assert_eq!(parsed.overrides.min_memory_mb, Some(2048));
    assert_eq!(
        parsed.overrides.isolation,
        InstanceIsolationOverride::ForceShared
    );
    Ok(())
}

//! 本地实例覆写配置模型与版本目录扫描集成单元测试。

#[path = "instance/manager.rs"]
mod manager;

#[path = "instance/manager_hardening.rs"]
mod manager_hardening;

#[path = "instance/world.rs"]
mod world;

#[path = "instance/world_security.rs"]
mod world_security;

use std::fs;
use std::path::{Path, PathBuf};

use silex_core::config::{InstanceIsolationOverride, IsolationPolicy};
use silex_core::error::{CoreError, Result};
use silex_core::instance::{
    DEFAULT_MAX_MEMORY_MB, DEFAULT_MIN_MEMORY_MB, DEFAULT_WINDOW_HEIGHT, DEFAULT_WINDOW_WIDTH,
    INSTANCE_CONFIG_FILE_NAME, InstanceConfig, load_instance, scan_instances,
};
use silex_core::minecraft::VersionType;
use uuid::Uuid;

/// 临时测试目录 RAII 清理守卫。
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

fn io_err(path: &Path, source: std::io::Error) -> CoreError {
    CoreError::Io {
        path: path.to_path_buf(),
        source,
    }
}

fn write_text(path: &Path, content: &str) -> Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|s| io_err(parent, s))?;
    }
    fs::write(path, content).map_err(|s| io_err(path, s))
}

#[test]
fn load_from_dir_returns_default_when_missing() -> Result<()> {
    let guard = TempDirGuard::new("inst-missing")?;
    let loaded = InstanceConfig::load_from_dir(guard.path())?;
    assert_eq!(loaded, InstanceConfig::default());
    Ok(())
}

#[test]
fn save_and_load_roundtrip_atomically_without_tmp_residue() -> Result<()> {
    let guard = TempDirGuard::new("inst-roundtrip")?;
    let mut cfg = InstanceConfig {
        isolation: InstanceIsolationOverride::ForceShared,
        java_path: Some(PathBuf::from("C:/Java/jdk-21/bin/javaw.exe")),
        min_memory_mb: Some(1024),
        max_memory_mb: Some(4096),
        window_width: Some(1280),
        window_height: Some(720),
        custom_jvm_args: vec!["-XX:+UseG1GC".to_owned()],
    };

    let saved_path = cfg.save_to_dir(guard.path())?;
    assert_eq!(saved_path, guard.path().join(INSTANCE_CONFIG_FILE_NAME));
    assert_eq!(InstanceConfig::load_from_dir(guard.path())?, cfg);

    cfg.isolation = InstanceIsolationOverride::ForceIsolated;
    cfg.max_memory_mb = Some(6144);
    cfg.save_to_dir(guard.path())?;
    assert_eq!(InstanceConfig::load_from_dir(guard.path())?, cfg);

    for entry in fs::read_dir(guard.path()).map_err(|s| io_err(guard.path(), s))? {
        let entry = entry.map_err(|s| io_err(guard.path(), s))?;
        let name = entry.file_name();
        let name = name.to_string_lossy();
        assert!(!name.ends_with(".tmp"), "unexpected tmp file: {name}");
    }
    Ok(())
}

#[test]
fn validate_rejects_invalid_memory_and_window_dimensions() -> Result<()> {
    let guard = TempDirGuard::new("inst-invalid")?;

    let cases = [
        InstanceConfig {
            min_memory_mb: Some(4096),
            max_memory_mb: Some(2048),
            ..InstanceConfig::default()
        },
        InstanceConfig {
            min_memory_mb: Some(0),
            ..InstanceConfig::default()
        },
        InstanceConfig {
            max_memory_mb: Some(0),
            ..InstanceConfig::default()
        },
        InstanceConfig {
            window_width: Some(0),
            ..InstanceConfig::default()
        },
        InstanceConfig {
            window_height: Some(0),
            ..InstanceConfig::default()
        },
    ];

    for invalid in cases {
        assert!(matches!(
            invalid.validate(),
            Err(CoreError::InvalidConfig { .. })
        ));
        assert!(matches!(
            invalid.save_to_dir(guard.path()),
            Err(CoreError::InvalidConfig { .. })
        ));
        assert!(matches!(
            invalid.resolve(Path::new("mc_root"), "1.21.4", IsolationPolicy::Isolated),
            Err(CoreError::InvalidConfig { .. })
        ));
    }

    let bad_toml = "min_memory_mb = 4096\nmax_memory_mb = 1024\n";
    assert!(matches!(
        InstanceConfig::from_toml_str(bad_toml),
        Err(CoreError::InvalidConfig { .. })
    ));
    Ok(())
}

#[test]
fn resolve_merges_global_isolation_and_memory_bounds() -> Result<()> {
    let root = Path::new("mc_root");

    let inherit_cfg = InstanceConfig::default();
    let res_iso = inherit_cfg.resolve(root, "1.21.4", IsolationPolicy::Isolated)?;
    assert!(res_iso.isolated);
    assert_eq!(res_iso.game_dir, root.join("versions").join("1.21.4"));
    assert_eq!(res_iso.min_memory_mb, DEFAULT_MIN_MEMORY_MB);
    assert_eq!(res_iso.max_memory_mb, DEFAULT_MAX_MEMORY_MB);
    assert_eq!(res_iso.window_width, DEFAULT_WINDOW_WIDTH);
    assert_eq!(res_iso.window_height, DEFAULT_WINDOW_HEIGHT);

    let force_shared = InstanceConfig {
        isolation: InstanceIsolationOverride::ForceShared,
        min_memory_mb: Some(4096),
        ..InstanceConfig::default()
    };
    let resolved_force_shared = force_shared.resolve(root, "1.21.4", IsolationPolicy::Isolated)?;
    assert!(!resolved_force_shared.isolated);
    assert_eq!(resolved_force_shared.game_dir, root);
    assert_eq!(resolved_force_shared.min_memory_mb, 4096);
    assert_eq!(resolved_force_shared.max_memory_mb, 4096);

    let force_isolated = InstanceConfig {
        isolation: InstanceIsolationOverride::ForceIsolated,
        max_memory_mb: Some(256),
        ..InstanceConfig::default()
    };
    let resolved_force_iso = force_isolated.resolve(root, "1.8.9", IsolationPolicy::Isolated)?;
    assert!(resolved_force_iso.isolated);
    assert_eq!(
        resolved_force_iso.game_dir,
        root.join("versions").join("1.8.9")
    );
    assert_eq!(resolved_force_iso.min_memory_mb, 256);
    assert_eq!(resolved_force_iso.max_memory_mb, 256);
    Ok(())
}

#[test]
fn scan_returns_empty_report_when_versions_dir_missing() -> Result<()> {
    let guard = TempDirGuard::new("scan-empty")?;
    let report = scan_instances(guard.path(), IsolationPolicy::Isolated)?;
    assert!(report.instances.is_empty());
    assert!(report.skipped.is_empty());
    Ok(())
}

#[test]
fn scan_sorts_versions_applies_overrides_and_skips_corrupted_dirs() -> Result<()> {
    let guard = TempDirGuard::new("scan-multi")?;
    let mc_root = guard.path();
    let versions = mc_root.join("versions");

    // 1. 1.8.9（老版元数据，无 javaVersion，含 client jar）
    let v189 = versions.join("1.8.9");
    write_text(
        &v189.join("1.8.9.json"),
        r#"{
            "id": "1.8.9",
            "type": "release",
            "mainClass": "net.minecraft.client.main.Main",
            "releaseTime": "2015-12-09T08:24:23+00:00"
        }"#,
    )?;
    write_text(&v189.join("1.8.9.jar"), "fake-jar")?;

    // 2. 1.21.4（新版元数据，Java 21，带 silex-instance.toml 强制共享覆写）
    let v1214 = versions.join("1.21.4");
    write_text(
        &v1214.join("1.21.4.json"),
        r#"{
            "id": "1.21.4",
            "type": "release",
            "mainClass": "net.minecraft.client.main.Main",
            "javaVersion": { "component": "java-runtime-delta", "majorVersion": 21 },
            "releaseTime": "2024-12-03T10:12:57+00:00"
        }"#,
    )?;
    let override_cfg = InstanceConfig {
        isolation: InstanceIsolationOverride::ForceShared,
        max_memory_mb: Some(4096),
        ..InstanceConfig::default()
    };
    override_cfg.save_to_dir(&v1214)?;

    // 3. 无 releaseTime 的自定义 Mod Loader 版本（应排在有 releaseTime 之后）
    let v_custom = versions.join("fabric-custom");
    write_text(
        &v_custom.join("fabric-custom.json"),
        r#"{
            "id": "fabric-custom",
            "inheritsFrom": "1.21.4",
            "mainClass": "net.fabricmc.loader.impl.launch.knot.KnotClient",
            "javaVersion": { "majorVersion": 21 }
        }"#,
    )?;

    // 4. 缺失 json 的空目录
    fs::create_dir_all(versions.join("empty-dir"))
        .map_err(|s| io_err(&versions.join("empty-dir"), s))?;

    // 5. 损坏 json 的目录
    write_text(
        &versions.join("broken-json").join("broken-json.json"),
        "{ not valid json",
    )?;

    // 6. 覆写配置损坏的目录
    let bad_toml_dir = versions.join("broken-toml");
    write_text(
        &bad_toml_dir.join("broken-toml.json"),
        r#"{
            "id": "broken-toml",
            "mainClass": "net.minecraft.client.main.Main"
        }"#,
    )?;
    write_text(
        &bad_toml_dir.join(INSTANCE_CONFIG_FILE_NAME),
        "min_memory_mb = [broken",
    )?;

    // 7. versions 下的普通文件应被静默忽略
    write_text(&versions.join("README.txt"), "ignored")?;

    let report = scan_instances(mc_root, IsolationPolicy::Isolated)?;

    let ids: Vec<&str> = report.instances.iter().map(|i| i.id.as_str()).collect();
    assert_eq!(ids, vec!["1.21.4", "1.8.9", "fabric-custom"]);

    let first = &report.instances[0];
    assert_eq!(first.id, "1.21.4");
    assert_eq!(first.required_java_major, 21);
    assert_eq!(first.version_type, Some(VersionType::Release));
    assert!(!first.has_client_jar);
    assert!(!first.isolated);
    assert_eq!(first.game_dir, mc_root);
    assert_eq!(first.config, override_cfg);

    let second = &report.instances[1];
    assert_eq!(second.id, "1.8.9");
    assert_eq!(second.required_java_major, 8);
    assert!(second.has_client_jar);
    assert!(second.isolated);
    assert_eq!(second.game_dir, v189);

    let third = &report.instances[2];
    assert_eq!(third.inherits_from.as_deref(), Some("1.21.4"));
    assert!(third.release_time.is_none());

    let skipped_names: Vec<&str> = report.skipped.iter().map(|s| s.dir_name.as_str()).collect();
    assert_eq!(
        skipped_names,
        vec!["broken-json", "broken-toml", "empty-dir"]
    );
    Ok(())
}

#[test]
fn load_instance_loads_single_version_and_blocks_path_traversal() -> Result<()> {
    let guard = TempDirGuard::new("load-single")?;
    let mc_root = guard.path();
    let v_dir = mc_root.join("versions").join("1.21.4");
    write_text(
        &v_dir.join("1.21.4.json"),
        r#"{
            "id": "1.21.4",
            "type": "release",
            "mainClass": "net.minecraft.client.main.Main",
            "javaVersion": { "majorVersion": 21 }
        }"#,
    )?;

    let loaded = load_instance(mc_root, "1.21.4", IsolationPolicy::Isolated)?;
    assert_eq!(loaded.id, "1.21.4");
    assert_eq!(loaded.required_java_major, 21);
    assert!(loaded.isolated);
    assert_eq!(loaded.game_dir, v_dir);

    for evil in ["../evil", "..\\evil", "..", ".", "", "a/b", "a\\b"] {
        assert!(
            matches!(
                load_instance(mc_root, evil, IsolationPolicy::Isolated),
                Err(CoreError::InvalidConfig { .. })
            ),
            "expected path traversal rejection for {evil:?}"
        );
    }
    Ok(())
}

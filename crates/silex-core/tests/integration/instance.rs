//! 本地实例覆写配置模型与版本目录扫描集成单元测试。

mod manager;
mod manager_hardening;
mod world;
mod world_security;

use std::fs;
use std::path::{Path, PathBuf};

use silex_core::config::InstanceIsolationOverride;
use silex_core::error::{CoreError, Result};
use silex_core::instance::{INSTANCE_CONFIG_FILE_NAME, InstanceConfig};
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
    }

    let bad_toml = "min_memory_mb = 4096\nmax_memory_mb = 1024\n";
    assert!(matches!(
        InstanceConfig::from_toml_str(bad_toml),
        Err(CoreError::InvalidConfig { .. })
    ));
    Ok(())
}

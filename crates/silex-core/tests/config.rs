//! `config` 模块（版本隔离、配置模型、持久化存储）单元测试。

use std::fs;
use std::path::{Path, PathBuf};

use silex_core::config::{
    AppConfig, ConfigLoadStatus, ConfigStore, InstanceIsolationOverride, IsolationPolicy,
    LauncherPaths, ProxyConfig, resolve_game_dir,
};
use silex_core::error::{CoreError, Result};
use silex_core::net::MirrorPolicy;
use uuid::Uuid;

fn io_err(path: &Path, source: std::io::Error) -> CoreError {
    CoreError::Io {
        path: path.to_path_buf(),
        source,
    }
}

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

#[test]
fn resolves_game_dir_with_global_and_override_policies() {
    let root = Path::new("mc_root");

    assert_eq!(
        resolve_game_dir(
            root,
            "1.21.4",
            IsolationPolicy::Isolated,
            InstanceIsolationOverride::Inherit
        ),
        PathBuf::from("mc_root").join("versions").join("1.21.4")
    );

    assert_eq!(
        resolve_game_dir(
            root,
            "1.21.4",
            IsolationPolicy::Isolated,
            InstanceIsolationOverride::ForceShared
        ),
        PathBuf::from("mc_root")
    );

    assert_eq!(
        resolve_game_dir(
            root,
            "1.21.4",
            IsolationPolicy::Shared,
            InstanceIsolationOverride::ForceIsolated
        ),
        PathBuf::from("mc_root").join("versions").join("1.21.4")
    );
}

#[test]
fn default_config_enables_isolation_and_auto_mirror() -> Result<()> {
    let paths = LauncherPaths::from_root("sandbox");
    let cfg = AppConfig::with_default_minecraft_dir(paths.default_minecraft_dir());
    assert_eq!(cfg.isolation, IsolationPolicy::Isolated);
    assert_eq!(cfg.mirror, MirrorPolicy::Auto);
    assert_eq!(cfg.max_concurrent_downloads, 32);
    assert_eq!(cfg.proxy, ProxyConfig::System);
    assert!(cfg.minecraft_dir.ends_with(".minecraft"));

    let encoded = cfg.to_toml_string()?;
    let decoded = AppConfig::from_toml_str(&encoded)?;
    assert_eq!(decoded, cfg);
    Ok(())
}

#[test]
fn load_returns_default_when_config_missing() -> Result<()> {
    let guard = TempDirGuard::new("cfg-missing")?;
    let paths = LauncherPaths::from_root(guard.path());
    let store = ConfigStore::from_paths(&paths);

    let outcome = store.load()?;
    assert_eq!(outcome.status, ConfigLoadStatus::CreatedDefault);
    assert_eq!(
        outcome.config,
        AppConfig::with_default_minecraft_dir(paths.default_minecraft_dir())
    );
    assert!(!store.config_path().exists());
    Ok(())
}

#[test]
fn save_and_load_roundtrip_and_overwrite_without_tmp_residue() -> Result<()> {
    let guard = TempDirGuard::new("cfg-roundtrip")?;
    let paths = LauncherPaths::from_root(guard.path());
    let store = ConfigStore::from_paths(&paths);

    let mut cfg = AppConfig::with_default_minecraft_dir(paths.default_minecraft_dir());
    cfg.max_concurrent_downloads = 16;
    cfg.proxy = ProxyConfig::Direct;
    store.save(&cfg)?;

    let first = store.load()?;
    assert_eq!(first.status, ConfigLoadStatus::Loaded);
    assert_eq!(first.config, cfg);

    cfg.isolation = IsolationPolicy::Shared;
    cfg.mirror = MirrorPolicy::OfficialOnly;
    cfg.max_concurrent_downloads = 64;
    store.save(&cfg)?;

    let second = store.load()?;
    assert_eq!(second.status, ConfigLoadStatus::Loaded);
    assert_eq!(second.config, cfg);

    for entry in fs::read_dir(&paths.config_dir).map_err(|s| io_err(&paths.config_dir, s))? {
        let entry = entry.map_err(|s| io_err(&paths.config_dir, s))?;
        let name = entry.file_name();
        let name = name.to_string_lossy();
        assert!(!name.ends_with(".tmp"), "unexpected tmp file: {name}");
    }
    Ok(())
}

#[test]
fn load_recovers_from_corrupted_toml_and_creates_backup() -> Result<()> {
    let guard = TempDirGuard::new("cfg-corrupted")?;
    let paths = LauncherPaths::from_root(guard.path());
    let store = ConfigStore::from_paths(&paths);

    fs::create_dir_all(&paths.config_dir).map_err(|s| io_err(&paths.config_dir, s))?;
    let broken_content = "minecraft_dir = [invalid toml";
    fs::write(store.config_path(), broken_content).map_err(|s| io_err(store.config_path(), s))?;

    let outcome = store.load()?;
    assert_eq!(
        outcome.config,
        AppConfig::with_default_minecraft_dir(paths.default_minecraft_dir())
    );

    match outcome.status {
        ConfigLoadStatus::RecoveredFromCorruption {
            backup_path,
            reason,
        } => {
            assert!(!reason.is_empty());
            assert!(backup_path.exists());
            let backed_up =
                fs::read_to_string(&backup_path).map_err(|s| io_err(&backup_path, s))?;
            assert_eq!(backed_up, broken_content);
        }
        other => {
            return Err(CoreError::InvalidConfig {
                detail: format!("expected RecoveredFromCorruption, got {other:?}"),
            });
        }
    }

    assert!(!store.config_path().exists());
    store.save(&outcome.config)?;
    let reloaded = store.load()?;
    assert_eq!(reloaded.status, ConfigLoadStatus::Loaded);
    assert_eq!(reloaded.config, outcome.config);
    Ok(())
}

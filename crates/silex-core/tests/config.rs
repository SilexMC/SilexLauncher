//! `platform::config` 模块（方案 A 目录布局、配置模型、旧配置迁移与持久化存储）单元测试。

use std::fs;
use std::path::{Path, PathBuf};

use silex_core::error::{CoreError, Result};
use silex_core::platform::config::{
    AppConfig, ConfigLoadStatus, ConfigStore, GameLanguageSyncMode, InstanceIsolationOverride,
    IsolationPolicy, LauncherPaths, ProxyConfig, StorageLayout, resolve_game_dir,
    resolve_game_dir_checked, validate_safe_id,
};
use silex_core::platform::net::MirrorPolicy;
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
fn resolves_plan_a_storage_layout_paths() {
    let paths = LauncherPaths::from_root("sandbox");
    let root = PathBuf::from("sandbox").join("data");
    assert_eq!(paths.default_silex_root(), root);
    assert_eq!(paths.default_minecraft_dir(), root);
    assert_eq!(paths.shared_dir(), root.join("shared"));
    assert_eq!(
        paths.shared_assets_dir(),
        root.join("shared").join("assets")
    );
    assert_eq!(
        paths.shared_libraries_dir(),
        root.join("shared").join("libraries")
    );
    assert_eq!(
        paths.shared_versions_dir(),
        root.join("shared").join("versions")
    );
    assert_eq!(
        paths.shared_runtimes_dir(),
        root.join("shared").join("runtimes")
    );
    assert_eq!(paths.resources_dir(), root.join("resources"));
    assert_eq!(
        paths.resources_blobs_dir(),
        root.join("resources").join("blobs")
    );
    assert_eq!(
        paths.resources_index_db(),
        root.join("resources").join("index.db")
    );
    assert_eq!(paths.instances_dir(), root.join("instances"));
    assert_eq!(
        paths.instance_dir("fabric-1.21.4"),
        root.join("instances").join("fabric-1.21.4")
    );

    let custom = StorageLayout::new(PathBuf::from("D:/SilexRoot"));
    assert_eq!(custom.root(), Path::new("D:/SilexRoot"));
    assert_eq!(
        custom.resources_index_db(),
        PathBuf::from("D:/SilexRoot")
            .join("resources")
            .join("index.db")
    );
}

#[test]
fn resolves_game_dir_with_isolated_policy() {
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
            InstanceIsolationOverride::ForceIsolated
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
}

#[test]
fn default_config_uses_plan_a_root_and_auto_mirror() -> Result<()> {
    let paths = LauncherPaths::from_root("sandbox");
    let cfg = AppConfig::with_default_minecraft_dir(paths.default_silex_root());
    assert_eq!(cfg.mirror, MirrorPolicy::Auto);
    assert_eq!(cfg.max_concurrent_downloads, 32);
    assert_eq!(cfg.proxy, ProxyConfig::System);
    assert_eq!(cfg.storage_layout(), paths.storage_layout());

    let encoded = cfg.to_toml_string()?;
    assert!(!encoded.contains("isolation"));
    let decoded = AppConfig::from_toml_str(&encoded)?;
    assert_eq!(decoded, cfg);
    Ok(())
}

#[test]
fn legacy_config_with_shared_isolation_upgrades_smoothly() -> Result<()> {
    let legacy_toml = r#"
minecraft_dir = "C:/Games/Silex"
isolation = "shared"
max_concurrent_downloads = 16

[mirror]
policy = "official_only"

[proxy]
mode = "direct"
"#;

    let decoded = AppConfig::from_toml_str(legacy_toml)?;
    assert_eq!(decoded.minecraft_dir, PathBuf::from("C:/Games/Silex"));
    assert_eq!(decoded.mirror, MirrorPolicy::OfficialOnly);
    assert_eq!(decoded.max_concurrent_downloads, 16);
    assert_eq!(decoded.proxy, ProxyConfig::Direct);

    let reencoded = decoded.to_toml_string()?;
    assert!(!reencoded.contains("isolation"));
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
        AppConfig::with_default_minecraft_dir(paths.default_silex_root())
    );
    assert!(!store.config_path().exists());
    Ok(())
}

#[test]
fn save_and_load_roundtrip_and_overwrite_without_tmp_residue() -> Result<()> {
    let guard = TempDirGuard::new("cfg-roundtrip")?;
    let paths = LauncherPaths::from_root(guard.path());
    let store = ConfigStore::from_paths(&paths);

    let mut cfg = AppConfig::with_default_minecraft_dir(paths.default_silex_root());
    cfg.max_concurrent_downloads = 16;
    cfg.proxy = ProxyConfig::Direct;
    store.save(&cfg)?;

    let first = store.load()?;
    assert_eq!(first.status, ConfigLoadStatus::Loaded);
    assert_eq!(first.config, cfg);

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
        AppConfig::with_default_minecraft_dir(paths.default_silex_root())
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

#[test]
fn validate_safe_id_enforces_cross_platform_rules() {
    let rejected = [
        "",
        "   ",
        " abc",
        "abc ",
        ".",
        "..",
        "a..b",
        "abc.",
        "a/b",
        "a\\b",
        "a\0b",
        "a\nb",
        "a:b",
        "a*b",
        "a?b",
        "a\"b",
        "a<b>b",
        "a|b",
        "CON",
        "con",
        "nul.txt",
        "COM1",
        "com9.log",
        "LPT1.json",
        "lpt9",
        "AUX .txt",
        "prn   ",
    ];
    for value in rejected {
        let res = validate_safe_id("test_id", value);
        assert!(
            matches!(res, Err(CoreError::InvalidConfig { .. })),
            "expected InvalidConfig for '{value:?}', got {res:?}"
        );
    }

    let accepted = [
        "console",
        "com10",
        "lpt0",
        "fabric-1.21.4",
        "1.21.4",
        "my_instance-01",
    ];
    for value in accepted {
        assert!(
            validate_safe_id("test_id", value).is_ok(),
            "expected Ok for '{value}'"
        );
    }
}

#[test]
fn try_instance_dir_and_resolve_game_dir_checked_validate_ids() -> Result<()> {
    let paths = LauncherPaths::from_root("sandbox");
    let layout = paths.storage_layout();

    assert_eq!(
        layout.try_instance_dir("fabric-1.21.4")?,
        layout.instance_dir("fabric-1.21.4")
    );
    assert_eq!(
        paths.try_instance_dir("fabric-1.21.4")?,
        paths.instance_dir("fabric-1.21.4")
    );

    for bad in ["", "../escape", "CON", "a/b", "nul.txt"] {
        assert!(matches!(
            layout.try_instance_dir(bad),
            Err(CoreError::InvalidConfig { .. })
        ));
        assert!(matches!(
            paths.try_instance_dir(bad),
            Err(CoreError::InvalidConfig { .. })
        ));
    }

    let mc_root = Path::new("mc_root");
    assert_eq!(
        resolve_game_dir_checked(
            mc_root,
            "1.21.4",
            IsolationPolicy::Isolated,
            InstanceIsolationOverride::Inherit
        )?,
        resolve_game_dir(
            mc_root,
            "1.21.4",
            IsolationPolicy::Isolated,
            InstanceIsolationOverride::Inherit
        )
    );
    for bad in ["", "../escape", "NUL.txt", "1.21.4/"] {
        assert!(matches!(
            resolve_game_dir_checked(
                mc_root,
                bad,
                IsolationPolicy::Isolated,
                InstanceIsolationOverride::ForceShared
            ),
            Err(CoreError::InvalidConfig { .. })
        ));
    }
    Ok(())
}

#[test]
fn theme_locale_java_and_misc_preferences_roundtrip_via_store() -> Result<()> {
    use silex_core::config::{
        JavaSettingsConfig, ThemeConfig, ThemeModeConfig, WindowBackdropConfig,
    };
    use silex_core::java::JavaRuntimeSource;

    let temp = TempDirGuard::new("prefs")?;
    let config_path = temp.path().join("config.toml");
    let default_mc = temp.path().join("mc");
    let store = ConfigStore::new(config_path, default_mc.clone());

    let mut cfg = AppConfig::with_default_minecraft_dir(default_mc);
    cfg.locale = Some("en-US".to_owned());
    cfg.diagnostic_log = true;
    cfg.update_include_prerelease = Some(true);
    cfg.theme = ThemeConfig {
        follow_system: true,
        mode: ThemeModeConfig::Light,
        accent: "emerald".to_owned(),
        backdrop: WindowBackdropConfig::Mica,
        backdrop_opacity_percent: 64,
    };
    cfg.java = JavaSettingsConfig {
        auto_select: false,
        selected_java_path: Some(Path::new("C:/Java/jdk-21/bin/java.exe").to_path_buf()),
        download_source: JavaRuntimeSource::Adoptium,
        custom_java_paths: vec![
            Path::new("C:/Java/jdk-21/bin/java.exe").to_path_buf(),
            Path::new("C:/Java/jdk-17/bin/java.exe").to_path_buf(),
        ],
    };

    store.save(&cfg)?;
    let loaded = store.load()?;
    assert_eq!(loaded.status, ConfigLoadStatus::Loaded);
    assert_eq!(loaded.config, cfg);
    assert!((loaded.config.theme.clamped_opacity_f32() - 0.64).abs() < f32::EPSILON);
    assert_eq!(ThemeConfig::opacity_f32_to_percent(0.05), 20);
    assert_eq!(ThemeConfig::opacity_f32_to_percent(0.99), 95);
    assert_eq!(ThemeConfig::opacity_f32_to_percent(0.72), 72);
    Ok(())
}

#[test]
fn legacy_config_without_new_preferences_fills_defaults() -> Result<()> {
    let raw = r#"
minecraft_dir = "C:/SilexData"
max_concurrent_downloads = 16
"#;
    let parsed = AppConfig::from_toml_str(raw)?;
    assert_eq!(parsed.locale, None);
    assert!(!parsed.diagnostic_log);
    assert_eq!(parsed.update_include_prerelease, None);
    assert!(!parsed.theme.follow_system);
    assert_eq!(parsed.theme.accent, "sky");
    assert_eq!(parsed.theme.backdrop_opacity_percent, 72);
    assert!(parsed.java.auto_select);
    assert_eq!(parsed.java.selected_java_path, None);
    assert!(parsed.java.custom_java_paths.is_empty());
    assert_eq!(
        parsed.game_language_sync,
        GameLanguageSyncMode::FirstLaunchOnly
    );
    Ok(())
}

#[test]
fn game_language_sync_mode_roundtrips_and_upgrades_legacy_bool() -> Result<()> {
    let legacy_true = r#"
minecraft_dir = "C:/SilexData"
auto_game_language = true
"#;
    assert_eq!(
        AppConfig::from_toml_str(legacy_true)?.game_language_sync,
        GameLanguageSyncMode::FirstLaunchOnly
    );

    let legacy_false = r#"
minecraft_dir = "C:/SilexData"
auto_game_language = false
"#;
    assert_eq!(
        AppConfig::from_toml_str(legacy_false)?.game_language_sync,
        GameLanguageSyncMode::Off
    );

    for mode in [
        GameLanguageSyncMode::Off,
        GameLanguageSyncMode::FirstLaunchOnly,
        GameLanguageSyncMode::Always,
    ] {
        let mut cfg = AppConfig::with_default_minecraft_dir(PathBuf::from("C:/SilexData"));
        cfg.game_language_sync = mode;
        let encoded = cfg.to_toml_string()?;
        let decoded = AppConfig::from_toml_str(&encoded)?;
        assert_eq!(decoded.game_language_sync, mode);
    }
    Ok(())
}

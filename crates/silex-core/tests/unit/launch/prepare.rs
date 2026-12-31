use std::path::PathBuf;

use uuid::Uuid;

use super::*;
use crate::config::{GameLanguageSyncMode, JavaSettingsConfig, StorageLayout};
use crate::error::CoreError;
use crate::instance::ResolvedInstanceSettings;
use crate::java::JavaArch;

struct TempDirGuard(PathBuf);

impl TempDirGuard {
    fn new(name: &str) -> std::io::Result<Self> {
        let dir =
            std::env::temp_dir().join(format!("silex-launch-prepare-{name}-{}", Uuid::new_v4()));
        std::fs::create_dir_all(&dir)?;
        Ok(Self(dir))
    }
}

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn apply_game_language_off_never_creates_or_modifies_options() -> std::io::Result<()> {
    let dir = TempDirGuard::new("lang-off")?;
    apply_game_language(&dir.0, "zh_cn", GameLanguageSyncMode::Off);
    assert!(!dir.0.join("options.txt").exists());

    std::fs::write(dir.0.join("options.txt"), "lang:en_us\nfov:0.5\n")?;
    apply_game_language(&dir.0, "zh_cn", GameLanguageSyncMode::Off);
    let content = std::fs::read_to_string(dir.0.join("options.txt"))?;
    assert_eq!(content, "lang:en_us\nfov:0.5\n");
    Ok(())
}

#[test]
fn apply_game_language_first_launch_only_respects_existing_options() -> std::io::Result<()> {
    let dir = TempDirGuard::new("lang-first")?;
    apply_game_language(&dir.0, "zh_CN", GameLanguageSyncMode::FirstLaunchOnly);
    let initial = std::fs::read_to_string(dir.0.join("options.txt"))?;
    assert_eq!(initial, "lang:zh_CN\n");

    // 玩家在游戏内修改为英文后，再次启动不应被覆写。
    std::fs::write(dir.0.join("options.txt"), "fov:0.5\nlang:en_US\n")?;
    apply_game_language(&dir.0, "zh_CN", GameLanguageSyncMode::FirstLaunchOnly);
    let after = std::fs::read_to_string(dir.0.join("options.txt"))?;
    assert_eq!(after, "fov:0.5\nlang:en_US\n");
    Ok(())
}

#[test]
fn apply_game_language_always_overwrites_or_appends_lang_line() -> std::io::Result<()> {
    let dir = TempDirGuard::new("lang-always")?;
    apply_game_language(&dir.0, "zh_cn", GameLanguageSyncMode::Always);
    assert_eq!(
        std::fs::read_to_string(dir.0.join("options.txt"))?,
        "lang:zh_cn\n"
    );

    // 覆盖已有的 lang: 行
    std::fs::write(
        dir.0.join("options.txt"),
        "fov:0.5\nlang:en_us\nmusic:1.0\n",
    )?;
    apply_game_language(&dir.0, "zh_cn", GameLanguageSyncMode::Always);
    assert_eq!(
        std::fs::read_to_string(dir.0.join("options.txt"))?,
        "fov:0.5\nlang:zh_cn\nmusic:1.0\n"
    );

    // options.txt 缺少 lang: 行时追加
    std::fs::write(dir.0.join("options.txt"), "fov:0.5\n")?;
    apply_game_language(&dir.0, "zh_CN", GameLanguageSyncMode::Always);
    assert_eq!(
        std::fs::read_to_string(dir.0.join("options.txt"))?,
        "fov:0.5\nlang:zh_CN\n"
    );
    Ok(())
}

#[test]
fn apply_prefer_java_exe_switches_sibling_binary_on_windows() -> std::io::Result<()> {
    let dir = TempDirGuard::new("prefer-java")?;
    let java_exe = dir.0.join("java.exe");
    let javaw_exe = dir.0.join("javaw.exe");
    std::fs::write(&java_exe, b"")?;
    std::fs::write(&javaw_exe, b"")?;

    let mut install = JavaInstallation {
        executable: javaw_exe.clone(),
        raw_version: "21.0.4".to_owned(),
        major_version: 21,
        vendor: None,
        arch: JavaArch::X64,
    };

    apply_prefer_java_exe(&mut install, true);
    #[cfg(target_os = "windows")]
    assert_eq!(install.executable, java_exe);
    #[cfg(not(target_os = "windows"))]
    assert_eq!(install.executable, javaw_exe);

    apply_prefer_java_exe(&mut install, false);
    assert_eq!(install.executable, javaw_exe);
    Ok(())
}

#[test]
fn resolve_java_returns_typed_invalid_java_path_for_instance_override() -> std::io::Result<()> {
    let dir = TempDirGuard::new("resolve-instance")?;
    let layout = StorageLayout::new(dir.0.join("root"));
    let missing_java = dir.0.join("missing").join("java");
    let instance = ResolvedInstanceSettings {
        isolated: true,
        game_dir: dir.0.join("instances").join("demo"),
        min_memory_mb: 512,
        max_memory_mb: 2048,
        java_path: Some(missing_java.clone()),
        custom_jvm_args: Vec::new(),
        window_width: 854,
        window_height: 480,
    };
    let java_cfg = JavaSettingsConfig::default();

    let err = resolve_java(&layout, &instance, &java_cfg, 21);
    assert!(matches!(
        err,
        Err(CoreError::InvalidJavaPath { path }) if path == missing_java
    ));
    Ok(())
}

#[test]
fn resolve_java_returns_typed_invalid_java_path_for_global_selection() -> std::io::Result<()> {
    let dir = TempDirGuard::new("resolve-global")?;
    let layout = StorageLayout::new(dir.0.join("root"));
    let missing_java = dir.0.join("missing-global").join("java");
    let instance = ResolvedInstanceSettings {
        isolated: true,
        game_dir: dir.0.join("instances").join("demo"),
        min_memory_mb: 512,
        max_memory_mb: 2048,
        java_path: None,
        custom_jvm_args: Vec::new(),
        window_width: 854,
        window_height: 480,
    };
    let java_cfg = JavaSettingsConfig {
        auto_select: false,
        selected_java_path: Some(missing_java.clone()),
        custom_java_paths: Vec::new(),
        ..JavaSettingsConfig::default()
    };

    let err = resolve_java(&layout, &instance, &java_cfg, 21);
    assert!(matches!(
        err,
        Err(CoreError::InvalidJavaPath { path }) if path == missing_java
    ));
    Ok(())
}

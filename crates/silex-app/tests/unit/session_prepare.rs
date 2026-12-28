use super::*;
use std::path::PathBuf;

struct TempDirGuard(PathBuf);

impl TempDirGuard {
    fn new(name: &str) -> Self {
        let dir =
            std::env::temp_dir().join(format!("silex-prepare-{name}-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).expect("create temp dir");
        Self(dir)
    }
}

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn apply_game_language_off_never_creates_or_modifies_options() {
    let dir = TempDirGuard::new("lang-off");
    apply_game_language(&dir.0, "zh_cn", GameLanguageSyncMode::Off);
    assert!(!dir.0.join("options.txt").exists());

    std::fs::write(dir.0.join("options.txt"), "lang:en_us\nfov:0.5\n").unwrap();
    apply_game_language(&dir.0, "zh_cn", GameLanguageSyncMode::Off);
    let content = std::fs::read_to_string(dir.0.join("options.txt")).unwrap();
    assert_eq!(content, "lang:en_us\nfov:0.5\n");
}

#[test]
fn apply_game_language_first_launch_only_respects_existing_options() {
    let dir = TempDirGuard::new("lang-first");
    apply_game_language(&dir.0, "zh_CN", GameLanguageSyncMode::FirstLaunchOnly);
    let initial = std::fs::read_to_string(dir.0.join("options.txt")).unwrap();
    assert_eq!(initial, "lang:zh_CN\n");

    // 玩家在游戏内修改为英文后，再次启动不应被覆写。
    std::fs::write(dir.0.join("options.txt"), "fov:0.5\nlang:en_US\n").unwrap();
    apply_game_language(&dir.0, "zh_CN", GameLanguageSyncMode::FirstLaunchOnly);
    let after = std::fs::read_to_string(dir.0.join("options.txt")).unwrap();
    assert_eq!(after, "fov:0.5\nlang:en_US\n");
}

#[test]
fn apply_game_language_always_overwrites_or_appends_lang_line() {
    let dir = TempDirGuard::new("lang-always");
    apply_game_language(&dir.0, "zh_cn", GameLanguageSyncMode::Always);
    assert_eq!(
        std::fs::read_to_string(dir.0.join("options.txt")).unwrap(),
        "lang:zh_cn\n"
    );

    // 覆盖已有的 lang: 行
    std::fs::write(
        dir.0.join("options.txt"),
        "fov:0.5\nlang:en_us\nmusic:1.0\n",
    )
    .unwrap();
    apply_game_language(&dir.0, "zh_cn", GameLanguageSyncMode::Always);
    assert_eq!(
        std::fs::read_to_string(dir.0.join("options.txt")).unwrap(),
        "fov:0.5\nlang:zh_cn\nmusic:1.0\n"
    );

    // options.txt 缺少 lang: 行时追加
    std::fs::write(dir.0.join("options.txt"), "fov:0.5\n").unwrap();
    apply_game_language(&dir.0, "zh_CN", GameLanguageSyncMode::Always);
    assert_eq!(
        std::fs::read_to_string(dir.0.join("options.txt")).unwrap(),
        "fov:0.5\nlang:zh_CN\n"
    );
}

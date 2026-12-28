//! 会话与日志切片集成测试（日志环形缓冲区与启动语言同步）。

use std::path::PathBuf;

use silex_app::test_support::features::session::{
    LogFilter, LogRingBuffer, MAX_LOG_LINES, apply_game_language,
};
use silex_core::config::GameLanguageSyncMode;
use silex_core::launch::{GameLogEvent, GameLogLevel, LogSanitizer, LogStream};

#[test]
fn log_ring_buffer_caps_at_5000_lines_and_filters_accurately() {
    let mut ring = LogRingBuffer::with_capacity(MAX_LOG_LINES);
    for idx in 0..(MAX_LOG_LINES + 200) {
        let level = if idx % 10 == 0 {
            GameLogLevel::Error
        } else {
            GameLogLevel::Info
        };
        ring.push(GameLogEvent {
            stream: LogStream::Stdout,
            level,
            message: format!("line-{idx}"),
        });
    }

    assert_eq!(ring.capacity(), 5_000);
    assert_eq!(ring.len(), 5_000);
    assert_eq!(ring.dropped_count(), 200);

    let filter = LogFilter {
        level: Some(GameLogLevel::Error),
        keyword: "line-519".to_owned(),
        auto_scroll: true,
    };
    let matched = ring.filtered(&filter);
    assert_eq!(matched.len(), 1);
    assert_eq!(matched[0].message, "line-5190");

    let exported = ring.export_plain_text();
    assert!(exported.contains("[ERROR] line-5190\n"));
    assert!(!exported.contains("line-0\n"));
}

#[test]
fn log_ring_buffer_export_preserves_sanitized_redactions() {
    let mut sanitizer = LogSanitizer::new();
    sanitizer.register_secret("super-secret-token-xyz");
    let raw_line =
        "Auth --accessToken super-secret-token-xyz Bearer eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiIxIn0.sig";
    let clean_line = sanitizer.sanitize(raw_line);

    let mut ring = LogRingBuffer::with_capacity(16);
    ring.push(GameLogEvent {
        stream: LogStream::Stdout,
        level: GameLogLevel::Warn,
        message: clean_line,
    });

    let exported = ring.export_plain_text();
    assert!(!exported.contains("super-secret-token-xyz"));
    assert!(!exported.contains("eyJhbGciOiJIUzI1NiJ9"));
    assert!(exported.contains("[WARN]"));
    assert!(exported.contains("[REDACTED]"));
}

struct TempDirGuard(PathBuf);

impl TempDirGuard {
    fn new(name: &str) -> std::io::Result<Self> {
        let dir =
            std::env::temp_dir().join(format!("silex-prepare-{name}-{}", uuid::Uuid::new_v4()));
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

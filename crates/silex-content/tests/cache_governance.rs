//! 动图流式解码预算、SQLite 缓存 PRAGMA 治理、分项配额与 mcmod 紧凑索引集成测试。

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::fs;
use std::io::Cursor;
use std::path::PathBuf;
use std::time::Duration;

use image::codecs::gif::{GifDecoder, GifEncoder, Repeat};
use image::{AnimationDecoder as _, Delay, Frame, Rgba, RgbaImage};
use rusqlite::Connection;
use silex_content::cache::{
    ANIMATED_ICON_MAX_DIMENSION, ANIMATED_ICON_MAX_FRAMES, DEFAULT_MAX_CACHE_BYTES,
    DEFAULT_MAX_IMAGE_CACHE_BYTES, DEFAULT_MAX_METADATA_CACHE_BYTES, HARD_TTL_PROJECT,
    HARD_TTL_SEARCH, HARD_TTL_VERSIONS, MAX_ANIMATED_DECODED_BYTES, MAX_VERSIONS_ENTRIES,
    RemoteCache, transcode_icon_preserving_animation_with_backdrop,
};
use silex_content::mcmod::{build_search_url, lookup_by_slug, project_wiki_url};
use silex_content::modrinth::ProjectType;
use uuid::Uuid;

struct TempDirGuard(PathBuf);

impl TempDirGuard {
    fn new(prefix: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("silex_gov_{prefix}_{}", Uuid::new_v4()));
        fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    fn path(&self) -> &std::path::Path {
        &self.0
    }
}

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn build_gif(width: u32, height: u32, frame_count: usize, delay_ms: u32) -> Vec<u8> {
    let mut frames = Vec::with_capacity(frame_count);
    for idx in 0..frame_count {
        let mut img = RgbaImage::from_pixel(
            width,
            height,
            Rgba([((idx * 41) % 256) as u8, 120, 200, 255]),
        );
        img.put_pixel(0, 0, Rgba([255, ((idx * 19) % 256) as u8, 0, 255]));
        frames.push(Frame::from_parts(
            img,
            0,
            0,
            Delay::from_numer_denom_ms(delay_ms, 1),
        ));
    }
    let mut out = Vec::new();
    {
        let mut encoder = GifEncoder::new_with_speed(&mut out, 10);
        encoder.set_repeat(Repeat::Infinite).unwrap();
        encoder.encode_frames(frames).unwrap();
    }
    out
}

#[test]
fn cache_and_animation_budget_constants_match_governance_policy() {
    assert_eq!(DEFAULT_MAX_CACHE_BYTES, 128 * 1024 * 1024);
    assert_eq!(DEFAULT_MAX_METADATA_CACHE_BYTES, 32 * 1024 * 1024);
    assert_eq!(DEFAULT_MAX_IMAGE_CACHE_BYTES, 96 * 1024 * 1024);
    assert_eq!(MAX_VERSIONS_ENTRIES, 200);
    assert_eq!(HARD_TTL_SEARCH, Duration::from_secs(7 * 24 * 60 * 60));
    assert_eq!(HARD_TTL_VERSIONS, Duration::from_secs(14 * 24 * 60 * 60));
    assert_eq!(HARD_TTL_PROJECT, Duration::from_secs(30 * 24 * 60 * 60));
    assert_eq!(ANIMATED_ICON_MAX_FRAMES, 16);
    assert_eq!(MAX_ANIMATED_DECODED_BYTES, 1024 * 1024);
}

#[test]
fn streaming_gif_decode_truncates_to_frame_and_byte_budget() {
    // 1. 64x64x24 帧（尺寸合规但帧数超 16）应截断重编码至 16 帧
    let over_frames_gif = build_gif(64, 64, 24, 40);
    let (bytes, w, h, ext, _light) =
        transcode_icon_preserving_animation_with_backdrop(&over_frames_gif).unwrap();
    assert_eq!(ext, "gif");
    assert_eq!((w, h), (64, 64));
    let frames = GifDecoder::new(Cursor::new(&bytes))
        .unwrap()
        .into_frames()
        .collect_frames()
        .unwrap();
    assert_eq!(frames.len(), ANIMATED_ICON_MAX_FRAMES);
    assert!((w as usize) * (h as usize) * 4 * frames.len() <= MAX_ANIMATED_DECODED_BYTES);

    // 2. 256x256x32 帧应缩放到 <= 128x128 并早停截断至 <= 16 帧、<= 1 MiB
    let large_gif = build_gif(256, 256, 32, 50);
    let (bytes2, w2, h2, ext2, _light2) =
        transcode_icon_preserving_animation_with_backdrop(&large_gif).unwrap();
    assert_eq!(ext2, "gif");
    assert!(w2 <= ANIMATED_ICON_MAX_DIMENSION && h2 <= ANIMATED_ICON_MAX_DIMENSION);
    let frames2 = GifDecoder::new(Cursor::new(&bytes2))
        .unwrap()
        .into_frames()
        .collect_frames()
        .unwrap();
    assert!(frames2.len() <= ANIMATED_ICON_MAX_FRAMES);
    assert!((w2 as usize) * (h2 as usize) * 4 * frames2.len() <= MAX_ANIMATED_DECODED_BYTES);
}

#[test]
fn sqlite_pragmas_upgrade_legacy_db_to_incremental_auto_vacuum_and_shrink_on_clear() {
    let tmp = TempDirGuard::new("sqlite_pragma");
    let db_path = tmp.path().join("remote_cache.db");
    let images_dir = tmp.path().join("images");

    // 模拟旧版 auto_vacuum = NONE（0）的既有数据库文件
    {
        let conn = Connection::open(&db_path).unwrap();
        conn.execute_batch("PRAGMA auto_vacuum = NONE; CREATE TABLE legacy_dummy(id INTEGER);")
            .unwrap();
        let av: i64 = conn
            .query_row("PRAGMA auto_vacuum", [], |row| row.get(0))
            .unwrap();
        assert_eq!(av, 0);
    }

    // 用 RemoteCache::open 打开后应自动切换为 INCREMENTAL（2）并配置 WAL
    let cache = RemoteCache::open(db_path.clone(), images_dir, DEFAULT_MAX_CACHE_BYTES).unwrap();
    // 构造不可压缩的高熵 ASCII 载荷，确保写入后触发物理页增长以验证 clear_all 回缩效果
    let mut state: u64 = 0x9E37_79B9_7F4A_7C15;
    let payload: String = (0..(32 * 1024))
        .map(|_| {
            state = state
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            (0x21 + ((state >> 32) as u8 % 94)) as char
        })
        .collect();
    for i in 0..20 {
        cache
            .put_metadata(&format!("k_{i}"), "modrinth:project", &payload, None, None)
            .unwrap();
    }
    let wal_path = tmp.path().join("remote_cache.db-wal");
    let total_disk_bytes = |db: &std::path::Path, wal: &std::path::Path| -> u64 {
        let db_len = fs::metadata(db).map(|m| m.len()).unwrap_or(0);
        let wal_len = fs::metadata(wal).map(|m| m.len()).unwrap_or(0);
        db_len + wal_len
    };
    let size_before_clear = total_disk_bytes(&db_path, &wal_path);
    assert!(
        size_before_clear > 500 * 1024,
        "expected combined db+wal size > 500 KiB, got {size_before_clear}"
    );

    // 清空后应执行 VACUUM 与 WAL 截断，物理文件体积显著回缩
    cache.clear_all().unwrap();
    let size_after_clear = total_disk_bytes(&db_path, &wal_path);
    assert!(
        size_after_clear < size_before_clear / 4,
        "expected db+wal to shrink after clear_all: before={size_before_clear}, after={size_after_clear}"
    );
    drop(cache);

    // 验证持久化到文件头的 auto_vacuum 与 journal_mode
    let verify_conn = Connection::open(&db_path).unwrap();
    let auto_vacuum: i64 = verify_conn
        .query_row("PRAGMA auto_vacuum", [], |row| row.get(0))
        .unwrap();
    let journal_mode: String = verify_conn
        .query_row("PRAGMA journal_mode", [], |row| row.get(0))
        .unwrap();
    assert_eq!(auto_vacuum, 2);
    assert_eq!(journal_mode.to_ascii_lowercase(), "wal");
}

#[test]
fn mcmod_public_api_regression() {
    let sodium = lookup_by_slug("sodium").expect("sodium should exist");
    assert!(sodium.wiki_id > 0);
    assert_eq!(
        project_wiki_url(ProjectType::Mod, "sodium", "Sodium"),
        format!("https://www.mcmod.cn/class/{}.html", sodium.wiki_id)
    );
    assert_eq!(
        build_search_url("Sodium Extra"),
        "https://www.mcmod.cn/s?key=Sodium+Extra&site=all&filter=0"
    );
}

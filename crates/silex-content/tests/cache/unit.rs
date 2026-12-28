#![allow(clippy::unwrap_used, clippy::expect_used)]

mod stage2_governance;
mod stage3_concurrency;
mod v3_stage1;

use std::fs;
use std::io::Cursor;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use ::image::{ImageFormat, Rgba, RgbaImage};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

use super::*;
use crate::cache::schema::unix_timestamp_secs;
use crate::error::Result;

impl RemoteCache {
    fn set_metadata_timestamps(
        &self,
        key: &str,
        fetched_at: i64,
        last_accessed_at: i64,
    ) -> Result<()> {
        let conn = self.lock_write_conn()?;
        conn.execute(
            "UPDATE metadata_cache SET fetched_at = ?2, last_accessed_at = ?3 WHERE cache_key = ?1",
            rusqlite::params![key, fetched_at, last_accessed_at],
        )?;
        Ok(())
    }

    fn set_image_timestamps(
        &self,
        url_hash: &str,
        fetched_at: i64,
        last_accessed_at: i64,
    ) -> Result<()> {
        let conn = self.lock_write_conn()?;
        conn.execute(
            "UPDATE image_cache SET fetched_at = ?2, last_accessed_at = ?3 WHERE url_hash = ?1",
            rusqlite::params![url_hash, fetched_at, last_accessed_at],
        )?;
        Ok(())
    }
}

struct TempDirGuard(PathBuf);

impl TempDirGuard {
    fn new(prefix: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("silex_cache_{prefix}_{}", Uuid::new_v4()));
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

fn make_png_bytes(width: u32, height: u32) -> Vec<u8> {
    let mut img = RgbaImage::new(width, height);
    for (x, y, pixel) in img.enumerate_pixels_mut() {
        *pixel = Rgba([(x % 256) as u8, (y % 256) as u8, 128, 255]);
    }
    let mut buf = Vec::new();
    ::image::DynamicImage::ImageRgba8(img)
        .write_to(&mut Cursor::new(&mut buf), ImageFormat::Png)
        .unwrap();
    buf
}

fn make_animated_gif_bytes(width: u32, height: u32, frame_count: usize, delay_ms: u32) -> Vec<u8> {
    use ::image::codecs::gif::{GifEncoder, Repeat};
    use ::image::{Delay, Frame};

    let mut frames = Vec::with_capacity(frame_count);
    for idx in 0..frame_count {
        let mut img = RgbaImage::from_pixel(width, height, Rgba([0, 0, 0, 0]));
        let r = ((idx * 37) % 256) as u8;
        let g = ((idx * 73) % 256) as u8;
        let b = ((idx * 113) % 256) as u8;
        for y in (height / 4)..((height * 3) / 4) {
            for x in (width / 4)..((width * 3) / 4) {
                img.put_pixel(x, y, Rgba([r, g, b, 255]));
            }
        }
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
fn metadata_swr_304_stats_and_clear() {
    let tmp = TempDirGuard::new("meta_swr");
    let cache =
        RemoteCache::open_in_memory(tmp.path().join("images"), DEFAULT_MAX_CACHE_BYTES).unwrap();

    assert_eq!(cache.schema_version().unwrap(), REMOTE_CACHE_SCHEMA_VERSION);
    assert!(
        cache
            .get_metadata("modrinth:project:sodium", Duration::from_secs(300))
            .unwrap()
            .is_miss()
    );

    let payload = r#"{"id":"sodium","title":"Sodium"}"#;
    cache
        .put_metadata(
            "modrinth:project:sodium",
            "modrinth:project",
            payload,
            Some("\"etag-v1\""),
            Some("Wed, 01 Jan 2025 00:00:00 GMT"),
        )
        .unwrap();

    let fresh = cache
        .get_metadata("modrinth:project:sodium", Duration::from_secs(300))
        .unwrap();
    assert!(fresh.is_fresh());
    let entry = fresh.into_value().unwrap();
    assert_eq!(entry.payload, payload);
    assert_eq!(entry.etag.as_deref(), Some("\"etag-v1\""));
    assert_eq!(entry.size_bytes, payload.len() as u64);

    let now = unix_timestamp_secs();
    cache
        .set_metadata_timestamps("modrinth:project:sodium", now - 600, now - 600)
        .unwrap();
    let stale = cache
        .get_metadata("modrinth:project:sodium", Duration::from_secs(300))
        .unwrap();
    assert!(stale.is_stale());

    cache
        .touch_metadata_revalidated("modrinth:project:sodium", Some("\"etag-v2\""), None)
        .unwrap();
    let revalidated = cache
        .get_metadata("modrinth:project:sodium", Duration::from_secs(300))
        .unwrap();
    assert!(revalidated.is_fresh());
    let entry = revalidated.into_value().unwrap();
    assert_eq!(entry.etag.as_deref(), Some("\"etag-v2\""));
    assert_eq!(
        entry.last_modified.as_deref(),
        Some("Wed, 01 Jan 2025 00:00:00 GMT")
    );

    let stats = cache.stats().unwrap();
    assert_eq!(stats.metadata_count, 1);
    assert_eq!(stats.metadata_bytes, payload.len() as u64);
    assert_eq!(stats.total_bytes, payload.len() as u64);

    cache.clear_all().unwrap();
    let after_clear = cache.stats().unwrap();
    assert_eq!(after_clear, CacheStats::default());
    assert!(
        cache
            .get_metadata("modrinth:project:sodium", Duration::from_secs(300))
            .unwrap()
            .is_miss()
    );
}

#[test]
fn metadata_lru_eviction_to_budget() {
    let tmp = TempDirGuard::new("meta_lru");
    let cache = RemoteCache::open_in_memory(tmp.path().join("images"), 120).unwrap();
    let body = "x".repeat(50);

    cache.put_metadata("k1", "test", &body, None, None).unwrap();
    cache.put_metadata("k2", "test", &body, None, None).unwrap();

    let now = unix_timestamp_secs();
    cache
        .set_metadata_timestamps("k1", now - 300, now - 300)
        .unwrap();
    cache
        .set_metadata_timestamps("k2", now - 100, now - 100)
        .unwrap();

    cache.put_metadata("k3", "test", &body, None, None).unwrap();

    assert!(
        cache
            .get_metadata("k1", Duration::from_secs(600))
            .unwrap()
            .is_miss()
    );
    assert!(
        cache
            .get_metadata("k2", Duration::from_secs(600))
            .unwrap()
            .is_fresh()
    );
    assert!(
        cache
            .get_metadata("k3", Duration::from_secs(600))
            .unwrap()
            .is_fresh()
    );
    assert!(cache.stats().unwrap().total_bytes <= 120);
}

#[test]
fn metadata_versions_lru_cap_and_hard_ttl_prune() {
    let tmp = TempDirGuard::new("versions_ttl");
    let cache =
        RemoteCache::open_in_memory(tmp.path().join("images"), DEFAULT_MAX_CACHE_BYTES).unwrap();

    // 写入超过 MAX_VERSIONS_ENTRIES（200）条，触发 100% 高水位后应滞后收口至 <= 85% 低水位，
    // 后续写入仍受分类上限约束且不超过 MAX_VERSIONS_ENTRIES。
    let total = MAX_VERSIONS_ENTRIES + 12;
    for i in 0..total {
        let key = format!("modrinth:versions:proj_{i:03}");
        cache
            .put_metadata(&key, "modrinth:versions", "[]", None, None)
            .unwrap();
        cache
            .set_metadata_timestamps(&key, 1_000_000 + i as i64, 1_000_000 + i as i64)
            .unwrap();
    }
    cache
        .put_metadata(
            "modrinth:versions:latest",
            "modrinth:versions",
            "[]",
            None,
            None,
        )
        .unwrap();
    let count_after_writes = cache.stats().unwrap().metadata_count;
    assert!(
        count_after_writes <= MAX_VERSIONS_ENTRIES as u64
            && count_after_writes >= (MAX_VERSIONS_ENTRIES as u64 * 85) / 100,
        "expected versions count in [85%, 100%], got {count_after_writes}"
    );

    // 验证硬 TTL 清理：search > 7d、versions > 14d、project > 30d 均被清理，未过期项保留
    let now = unix_timestamp_secs();
    cache
        .put_metadata("s_old", "modrinth:search", "old", None, None)
        .unwrap();
    cache
        .set_metadata_timestamps("s_old", now - 8 * 86_400, now - 8 * 86_400)
        .unwrap();
    cache
        .put_metadata("s_fresh", "modrinth:search", "fresh", None, None)
        .unwrap();
    cache
        .set_metadata_timestamps("s_fresh", now - 2 * 86_400, now - 2 * 86_400)
        .unwrap();
    cache
        .put_metadata("p_old", "modrinth:project", "old", None, None)
        .unwrap();
    cache
        .set_metadata_timestamps("p_old", now - 31 * 86_400, now - 31 * 86_400)
        .unwrap();
    cache
        .put_metadata("p_fresh", "modrinth:project", "fresh", None, None)
        .unwrap();
    cache
        .set_metadata_timestamps("p_fresh", now - 10 * 86_400, now - 10 * 86_400)
        .unwrap();

    let pruned = cache.prune_expired_metadata().unwrap();
    // 149 条旧 versions + s_old + p_old（latest 是刚写入的未过期）
    assert!(pruned >= 3);
    assert!(
        cache
            .get_metadata("s_old", Duration::from_secs(60))
            .unwrap()
            .is_miss()
    );
    assert!(
        cache
            .get_metadata("p_old", Duration::from_secs(60))
            .unwrap()
            .is_miss()
    );
    assert!(
        cache
            .get_metadata("s_fresh", Duration::from_secs(60))
            .unwrap()
            .value()
            .is_some()
    );
    assert!(
        cache
            .get_metadata("p_fresh", Duration::from_secs(60))
            .unwrap()
            .value()
            .is_some()
    );
    assert!(
        cache
            .get_metadata("modrinth:versions:latest", Duration::from_secs(60))
            .unwrap()
            .value()
            .is_some()
    );
}

#[test]
fn category_budget_eviction_enforces_metadata_and_image_caps_separately() {
    let tmp = TempDirGuard::new("cat_budget");
    let images_dir = tmp.path().join("images");
    // 总上限 500，元数据上限 100，图片上限 120
    let cache = RemoteCache::open_in_memory(images_dir.clone(), 500)
        .unwrap()
        .with_category_budgets(100, 120);

    let meta_body = "m".repeat(60);
    cache
        .put_metadata("m1", "test", &meta_body, None, None)
        .unwrap();
    let now = unix_timestamp_secs();
    cache
        .set_metadata_timestamps("m1", now - 200, now - 200)
        .unwrap();
    // 写入 m2（总元数据 120 > 100，但总缓存 120 <= 500）-> 仅淘汰 m1
    cache
        .put_metadata("m2", "test", &meta_body, None, None)
        .unwrap();

    assert!(
        cache
            .get_metadata("m1", Duration::from_secs(600))
            .unwrap()
            .is_miss()
    );
    assert!(
        cache
            .get_metadata("m2", Duration::from_secs(600))
            .unwrap()
            .is_fresh()
    );
    assert!(cache.stats().unwrap().metadata_bytes <= 100);

    // 写入两张各 70 字节图片（总图片 140 > 120，总缓存 200 <= 500）-> 应淘汰较旧的图片而不淘汰 m2
    let p1 = images_dir.join("aa/img1.webp");
    let p2 = images_dir.join("bb/img2.webp");
    fs::create_dir_all(p1.parent().unwrap()).unwrap();
    fs::create_dir_all(p2.parent().unwrap()).unwrap();
    fs::write(&p1, vec![1u8; 70]).unwrap();
    fs::write(&p2, vec![2u8; 70]).unwrap();

    cache
        .upsert_image_record(&ImageCacheRecord {
            url_hash: "aa_hash".to_owned(),
            source_url: "https://example.test/1.webp".to_owned(),
            rel_path: "aa/img1.webp".to_owned(),
            width: 64,
            height: 64,
            size_bytes: 70,
            etag: None,
            fetched_at: now - 300,
            last_accessed_at: now - 300,
            light_backdrop: Some(false),
        })
        .unwrap();
    cache
        .upsert_image_record(&ImageCacheRecord {
            url_hash: "bb_hash".to_owned(),
            source_url: "https://example.test/2.webp".to_owned(),
            rel_path: "bb/img2.webp".to_owned(),
            width: 64,
            height: 64,
            size_bytes: 70,
            etag: None,
            fetched_at: now,
            last_accessed_at: now,
            light_backdrop: Some(false),
        })
        .unwrap();

    assert!(cache.get_image_record("aa_hash").unwrap().is_none());
    assert!(!p1.exists());
    assert!(cache.get_image_record("bb_hash").unwrap().is_some());
    assert!(p2.exists());
    assert!(
        cache
            .get_metadata("m2", Duration::from_secs(600))
            .unwrap()
            .is_fresh()
    );
    assert!(cache.stats().unwrap().image_bytes <= 120);
}

#[test]
fn transcode_icon_resizes_256_png_to_128_webp() {
    let png = make_png_bytes(256, 256);
    let (webp, width, height) = transcode_icon_to_webp_128(&png).unwrap();

    assert!(width <= ICON_MAX_DIMENSION && height <= ICON_MAX_DIMENSION);
    assert_eq!((width, height), (128, 128));
    assert!(webp.len() >= 12);
    assert_eq!(&webp[0..4], b"RIFF");
    assert_eq!(&webp[8..12], b"WEBP");
    let decoded = ::image::load_from_memory_with_format(&webp, ImageFormat::WebP).unwrap();
    assert_eq!(decoded.width(), 128);
    assert_eq!(decoded.height(), 128);

    let rect_png = make_png_bytes(256, 128);
    let (_, rw, rh) = transcode_icon_to_webp_128(&rect_png).unwrap();
    assert_eq!((rw, rh), (128, 64));
}

#[test]
fn icon_needs_light_backdrop_distinguishes_opaque_rounded_and_cutout_icons() {
    let opaque = make_png_bytes(64, 64);
    assert!(!icon_needs_light_backdrop(&opaque));

    let mut rounded = RgbaImage::from_pixel(64, 64, Rgba([40, 120, 220, 255]));
    for y in 0..10 {
        for x in 0..10 {
            rounded.put_pixel(x, y, Rgba([0, 0, 0, 0]));
            rounded.put_pixel(63 - x, y, Rgba([0, 0, 0, 0]));
            rounded.put_pixel(x, 63 - y, Rgba([0, 0, 0, 0]));
            rounded.put_pixel(63 - x, 63 - y, Rgba([0, 0, 0, 0]));
        }
    }
    let mut rounded_bytes = Vec::new();
    ::image::DynamicImage::ImageRgba8(rounded)
        .write_to(&mut Cursor::new(&mut rounded_bytes), ImageFormat::Png)
        .unwrap();
    assert!(!icon_needs_light_backdrop(&rounded_bytes));

    let mut cutout = RgbaImage::from_pixel(64, 64, Rgba([0, 0, 0, 0]));
    for y in 16..48 {
        for x in 16..48 {
            cutout.put_pixel(x, y, Rgba([220, 200, 150, 255]));
        }
    }
    let mut cutout_bytes = Vec::new();
    ::image::DynamicImage::ImageRgba8(cutout)
        .write_to(&mut Cursor::new(&mut cutout_bytes), ImageFormat::Png)
        .unwrap();
    assert!(icon_needs_light_backdrop(&cutout_bytes));
}

#[tokio::test]
async fn image_cache_disk_storage_self_heal_and_eviction() {
    let tmp = TempDirGuard::new("img_cache");
    let images_dir = tmp.path().join("images");
    let db_path = tmp.path().join("remote_cache.db");

    let server = MockServer::start().await;
    let png = make_png_bytes(256, 256);

    Mock::given(method("GET"))
        .and(path("/icon-a.png"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_bytes(png.clone())
                .insert_header("ETag", "\"img-etag-a\""),
        )
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(path("/icon-b.png"))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(png))
        .mount(&server)
        .await;

    let url_a = format!("{}/icon-a.png", server.uri());
    let url_b = format!("{}/icon-b.png", server.uri());

    let remote_cache =
        Arc::new(RemoteCache::open(db_path, images_dir.clone(), DEFAULT_MAX_CACHE_BYTES).unwrap());
    let image_cache = ImageCache::new(
        Arc::clone(&remote_cache),
        reqwest::Client::new(),
        ImageCache::default_url_resolver(),
    );

    let cached_a = image_cache
        .fetch_and_cache(&url_a, CancellationToken::new())
        .await
        .unwrap();
    assert_eq!((cached_a.width, cached_a.height), (128, 128));
    assert!(cached_a.path.is_file());

    let record_a = remote_cache
        .get_image_record(&cached_a.url_hash)
        .unwrap()
        .unwrap();
    let expected_rel = format!("{}/{}.webp", &cached_a.url_hash[..2], cached_a.url_hash);
    assert_eq!(record_a.rel_path, expected_rel);
    assert_eq!(record_a.etag.as_deref(), Some("\"img-etag-a\""));
    assert_eq!(images_dir.join(&record_a.rel_path), cached_a.path);

    let lookup = image_cache.get_cached_image(&url_a).unwrap();
    assert!(lookup.is_fresh());

    fs::remove_file(&cached_a.path).unwrap();
    assert!(image_cache.get_cached_image(&url_a).unwrap().is_miss());
    assert!(
        remote_cache
            .get_image_record(&cached_a.url_hash)
            .unwrap()
            .is_none()
    );

    let cached_a2 = image_cache
        .fetch_and_cache(&url_a, CancellationToken::new())
        .await
        .unwrap();
    assert!(cached_a2.path.is_file());

    let failing_cache = ImageCache::new(
        Arc::clone(&remote_cache),
        reqwest::Client::new(),
        Arc::new({
            let uri = server.uri();
            move |_| vec![format!("{uri}/missing-404.png")]
        }),
    );
    assert!(
        failing_cache
            .fetch_and_cache(&url_a, CancellationToken::new())
            .await
            .is_err()
    );
    assert!(cached_a2.path.is_file());
    assert!(image_cache.get_cached_image(&url_a).unwrap().is_fresh());

    let orphan_path = images_dir.join("ff").join("orphan.webp");
    fs::create_dir_all(orphan_path.parent().unwrap()).unwrap();
    fs::write(&orphan_path, b"orphan").unwrap();
    let cleaned = remote_cache.cleanup_orphan_image_files().unwrap();
    assert_eq!(cleaned, 1);
    assert!(!orphan_path.exists());

    let tiny_dir = tmp.path().join("tiny_images");
    let tiny_budget = cached_a2.size_bytes + 16;
    let tiny_remote = Arc::new(RemoteCache::open_in_memory(tiny_dir.clone(), tiny_budget).unwrap());
    let tiny_images = ImageCache::new(
        Arc::clone(&tiny_remote),
        reqwest::Client::new(),
        ImageCache::default_url_resolver(),
    );

    let img1 = tiny_images
        .fetch_and_cache(&url_a, CancellationToken::new())
        .await
        .unwrap();
    let now = unix_timestamp_secs();
    tiny_remote
        .set_image_timestamps(&img1.url_hash, now - 500, now - 500)
        .unwrap();
    assert!(img1.path.is_file());

    let img2 = tiny_images
        .fetch_and_cache(&url_b, CancellationToken::new())
        .await
        .unwrap();
    assert!(!img1.path.exists());
    assert!(img2.path.is_file());
    assert!(tiny_images.get_cached_image(&url_a).unwrap().is_miss());
    assert!(tiny_images.get_cached_image(&url_b).unwrap().is_fresh());
}

#[test]
fn remote_cache_v1_to_v2_migration_and_light_backdrop_backfill() {
    let tmp = TempDirGuard::new("v1_to_v2");
    let db_path = tmp.path().join("remote_cache.db");
    let images_dir = tmp.path().join("images");
    fs::create_dir_all(&images_dir).unwrap();

    let source_url = "https://cdn.example.test/cutout.webp";
    let hash = url_hash(source_url);
    let rel_path = format!("{}/{}.webp", &hash[..2], hash);
    let abs_path = images_dir.join(&rel_path);
    fs::create_dir_all(abs_path.parent().unwrap()).unwrap();

    let mut cutout = RgbaImage::from_pixel(64, 64, Rgba([0, 0, 0, 0]));
    for y in 16..48 {
        for x in 16..48 {
            cutout.put_pixel(x, y, Rgba([220, 200, 150, 255]));
        }
    }
    let mut webp_bytes = Vec::new();
    ::image::DynamicImage::ImageRgba8(cutout)
        .write_to(&mut Cursor::new(&mut webp_bytes), ImageFormat::WebP)
        .unwrap();
    fs::write(&abs_path, &webp_bytes).unwrap();

    {
        let conn = rusqlite::Connection::open(&db_path).unwrap();
        conn.execute_batch(
            r#"
            CREATE TABLE metadata_cache (
                cache_key TEXT PRIMARY KEY,
                category TEXT NOT NULL,
                payload TEXT NOT NULL,
                etag TEXT,
                last_modified TEXT,
                fetched_at INTEGER NOT NULL,
                last_accessed_at INTEGER NOT NULL,
                size_bytes INTEGER NOT NULL
            );
            CREATE TABLE image_cache (
                url_hash TEXT PRIMARY KEY,
                source_url TEXT NOT NULL,
                rel_path TEXT NOT NULL,
                width INTEGER NOT NULL,
                height INTEGER NOT NULL,
                size_bytes INTEGER NOT NULL,
                etag TEXT,
                fetched_at INTEGER NOT NULL,
                last_accessed_at INTEGER NOT NULL
            );
            PRAGMA user_version = 1;
            "#,
        )
        .unwrap();
        let now = unix_timestamp_secs();
        conn.execute(
            r#"
            INSERT INTO image_cache (
                url_hash, source_url, rel_path, width, height,
                size_bytes, etag, fetched_at, last_accessed_at
            ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, NULL, ?7, ?7)
            "#,
            rusqlite::params![
                hash,
                source_url,
                rel_path,
                64i64,
                64i64,
                webp_bytes.len() as i64,
                now
            ],
        )
        .unwrap();
    }

    let remote = Arc::new(
        RemoteCache::open(db_path.clone(), images_dir.clone(), DEFAULT_MAX_CACHE_BYTES).unwrap(),
    );
    assert_eq!(
        remote.schema_version().unwrap(),
        REMOTE_CACHE_SCHEMA_VERSION
    );
    let before = remote.get_image_record(&hash).unwrap().unwrap();
    assert_eq!(before.light_backdrop, None);

    let image_cache = ImageCache::new(
        Arc::clone(&remote),
        reqwest::Client::new(),
        ImageCache::default_url_resolver(),
    );
    let hit = image_cache
        .get_cached_image_with_bytes(source_url)
        .unwrap()
        .into_value()
        .unwrap();
    assert_eq!(hit.0.light_backdrop, Some(true));
    assert_eq!(hit.1, webp_bytes);

    let after = remote.get_image_record(&hash).unwrap().unwrap();
    assert_eq!(after.light_backdrop, Some(true));

    let remote_reopened = RemoteCache::open(db_path, images_dir, DEFAULT_MAX_CACHE_BYTES).unwrap();
    assert_eq!(
        remote_reopened.schema_version().unwrap(),
        REMOTE_CACHE_SCHEMA_VERSION
    );
    assert_eq!(
        remote_reopened
            .get_image_record(&hash)
            .unwrap()
            .unwrap()
            .light_backdrop,
        Some(true)
    );
}

#[test]
fn animated_icon_streaming_truncates_frames_and_degrades_when_oversized() {
    use ::image::AnimationDecoder as _;
    use ::image::codecs::gif::GifDecoder;

    // 1. 预算内小动图（64x64x4 帧）应原样保留
    let small_gif = make_animated_gif_bytes(64, 64, 4, 80);
    let (kept, kw, kh, kext, klight) =
        transcode_icon_preserving_animation_with_backdrop(&small_gif).unwrap();
    assert_eq!(kext, "gif");
    assert_eq!((kw, kh), (64, 64));
    assert_eq!(kept, small_gif);
    assert!(klight);

    // 2. 超预算大动图（256x256x36 帧）应流式缩放至 128x128 并早停截断至 <= 16 帧与 <= 1 MiB
    let large_gif = make_animated_gif_bytes(256, 256, 36, 50);
    let (norm_bytes, nw, nh, next, nlight) =
        transcode_icon_preserving_animation_with_backdrop(&large_gif).unwrap();
    assert_eq!(next, "gif");
    assert_eq!((nw, nh), (128, 128));
    assert!(norm_bytes.len() <= MAX_REENCODED_ANIMATED_BYTES);
    assert!(nlight);

    let decoded_frames = GifDecoder::new(Cursor::new(&norm_bytes))
        .unwrap()
        .into_frames()
        .collect_frames()
        .unwrap();
    assert_eq!(decoded_frames.len(), ANIMATED_ICON_MAX_FRAMES);
    let decoded_rgba_bytes = (nw as usize) * (nh as usize) * 4 * decoded_frames.len();
    assert!(decoded_rgba_bytes <= MAX_ANIMATED_DECODED_BYTES);

    // 3. 重编码结果超过落盘上限时应自动降级为 128x128 静态 WebP
    let (fallback_bytes, fw, fh, fext, flight) =
        crate::cache::image_codec::transcode_icon_preserving_animation_with_budget(&large_gif, 64)
            .unwrap();
    assert_eq!(fext, "webp");
    assert_eq!((fw, fh), (128, 128));
    assert!(flight);
    assert_eq!(&fallback_bytes[0..4], b"RIFF");
    assert_eq!(&fallback_bytes[8..12], b"WEBP");
}

#[test]
fn oversized_legacy_cached_icon_self_heals_on_read() {
    let tmp = TempDirGuard::new("self_heal_oversized");
    let images_dir = tmp.path().join("images");
    let remote =
        Arc::new(RemoteCache::open_in_memory(images_dir.clone(), DEFAULT_MAX_CACHE_BYTES).unwrap());

    let source_url = "https://cdn.modrinth.com/data/prominence/icon.webp";
    let hash = url_hash(source_url);
    let old_rel = format!("{}/{}.webp", &hash[..2], hash);
    let old_abs = images_dir.join(&old_rel);
    fs::create_dir_all(old_abs.parent().unwrap()).unwrap();

    let oversized_gif = make_animated_gif_bytes(256, 256, 30, 50);
    fs::write(&old_abs, &oversized_gif).unwrap();

    let now = unix_timestamp_secs();
    remote
        .upsert_image_record(&ImageCacheRecord {
            url_hash: hash.clone(),
            source_url: source_url.to_owned(),
            rel_path: old_rel,
            width: 256,
            height: 256,
            size_bytes: oversized_gif.len() as u64,
            etag: Some("\"legacy\"".to_owned()),
            fetched_at: now,
            last_accessed_at: now,
            light_backdrop: None,
        })
        .unwrap();

    let image_cache = ImageCache::new(
        Arc::clone(&remote),
        reqwest::Client::new(),
        ImageCache::default_url_resolver(),
    );

    let (healed, healed_bytes) = image_cache
        .get_cached_image_with_bytes(source_url)
        .unwrap()
        .into_value()
        .unwrap();
    assert!(healed.width <= ICON_MAX_DIMENSION && healed.height <= ICON_MAX_DIMENSION);
    assert_eq!(healed.light_backdrop, Some(true));
    assert!(healed.path.is_file());
    assert!(!healed_bytes.is_empty());

    assert_eq!(
        healed.path.extension().and_then(|s| s.to_str()),
        Some("gif")
    );
    assert!(!old_abs.exists());

    let db_row = remote.get_image_record(&hash).unwrap().unwrap();
    assert_eq!(db_row.width, 128);
    assert_eq!(db_row.height, 128);
    assert_eq!(db_row.light_backdrop, Some(true));
    assert_eq!(db_row.etag.as_deref(), Some("\"legacy\""));
    assert!(db_row.rel_path.ends_with(".gif"));
}

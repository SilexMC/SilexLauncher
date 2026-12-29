//! 图标转码、底色判定、动图流式预算降级与存量超尺寸自愈集成测试。

use std::fs;
use std::io::Cursor;
use std::sync::Arc;

use image::codecs::gif::{GifDecoder, GifEncoder, Repeat};
use image::{AnimationDecoder as _, Delay, Frame, ImageFormat, Rgba, RgbaImage};
use silex_content::cache::{
    ANIMATED_ICON_MAX_DIMENSION, ANIMATED_ICON_MAX_FRAMES, DEFAULT_MAX_CACHE_BYTES,
    ICON_MAX_DIMENSION, ImageCache, ImageCacheRecord, MAX_ANIMATED_DECODED_BYTES,
    MAX_REENCODED_ANIMATED_BYTES, REMOTE_CACHE_SCHEMA_VERSION, RemoteCache,
    icon_needs_light_backdrop, transcode_icon_preserving_animation_with_backdrop,
    transcode_icon_to_webp_128, url_hash,
};
use silex_content::test_support::{
    transcode_icon_preserving_animation_with_budget, unix_timestamp_secs, upsert_image_record,
};
use tokio_util::sync::CancellationToken;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

use crate::integration::common::{
    TempDirGuard, make_animated_gif_bytes, make_png_bytes, set_image_timestamps,
};

fn build_opaque_gif(width: u32, height: u32, frame_count: usize, delay_ms: u32) -> Vec<u8> {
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
fn transcode_icon_resizes_256_png_to_128_webp() {
    let png = make_png_bytes(256, 256);
    let (webp, width, height) = transcode_icon_to_webp_128(&png).unwrap();

    assert!(width <= ICON_MAX_DIMENSION && height <= ICON_MAX_DIMENSION);
    assert_eq!((width, height), (128, 128));
    assert!(webp.len() >= 12);
    assert_eq!(&webp[0..4], b"RIFF");
    assert_eq!(&webp[8..12], b"WEBP");
    let decoded = image::load_from_memory_with_format(&webp, ImageFormat::WebP).unwrap();
    assert_eq!((decoded.width(), decoded.height()), (128, 128));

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
    image::DynamicImage::ImageRgba8(rounded)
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
    image::DynamicImage::ImageRgba8(cutout)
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
    assert_eq!(
        record_a.rel_path,
        format!("{}/{}.webp", &cached_a.url_hash[..2], cached_a.url_hash)
    );
    assert_eq!(record_a.etag.as_deref(), Some("\"img-etag-a\""));
    assert_eq!(images_dir.join(&record_a.rel_path), cached_a.path);
    assert!(image_cache.get_cached_image(&url_a).unwrap().is_fresh());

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
    assert_eq!(remote_cache.cleanup_orphan_image_files().unwrap(), 1);
    assert!(!orphan_path.exists());

    let tiny_dir = tmp.path().join("tiny_images");
    let tiny_remote =
        Arc::new(RemoteCache::open_in_memory(tiny_dir, cached_a2.size_bytes + 16).unwrap());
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
    set_image_timestamps(&tiny_remote, &img1.url_hash, now - 500, now - 500);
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
    image::DynamicImage::ImageRgba8(cutout)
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
    assert_eq!(
        remote
            .get_image_record(&hash)
            .unwrap()
            .unwrap()
            .light_backdrop,
        None
    );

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
    assert_eq!(
        remote
            .get_image_record(&hash)
            .unwrap()
            .unwrap()
            .light_backdrop,
        Some(true)
    );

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
fn streaming_gif_decode_truncates_to_frame_and_byte_budget() {
    let over_frames_gif = build_opaque_gif(64, 64, 24, 40);
    let (bytes, w, h, ext, _light) =
        transcode_icon_preserving_animation_with_backdrop(&over_frames_gif).unwrap();
    assert_eq!((ext, w, h), ("gif", 64, 64));
    let frames = GifDecoder::new(Cursor::new(&bytes))
        .unwrap()
        .into_frames()
        .collect_frames()
        .unwrap();
    assert_eq!(frames.len(), ANIMATED_ICON_MAX_FRAMES);
    assert!((w as usize) * (h as usize) * 4 * frames.len() <= MAX_ANIMATED_DECODED_BYTES);

    let large_gif = build_opaque_gif(256, 256, 32, 50);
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
fn animated_icon_streaming_truncates_frames_and_degrades_when_oversized() {
    let small_gif = make_animated_gif_bytes(64, 64, 4, 80);
    let (kept, kw, kh, kext, klight) =
        transcode_icon_preserving_animation_with_backdrop(&small_gif).unwrap();
    assert_eq!((kext, kw, kh), ("gif", 64, 64));
    assert_eq!(kept, small_gif);
    assert!(klight);

    let large_gif = make_animated_gif_bytes(256, 256, 36, 50);
    let (norm_bytes, nw, nh, next, nlight) =
        transcode_icon_preserving_animation_with_backdrop(&large_gif).unwrap();
    assert_eq!((next, nw, nh), ("gif", 128, 128));
    assert!(norm_bytes.len() <= MAX_REENCODED_ANIMATED_BYTES);
    assert!(nlight);

    let decoded_frames = GifDecoder::new(Cursor::new(&norm_bytes))
        .unwrap()
        .into_frames()
        .collect_frames()
        .unwrap();
    assert_eq!(decoded_frames.len(), ANIMATED_ICON_MAX_FRAMES);
    assert!((nw as usize) * (nh as usize) * 4 * decoded_frames.len() <= MAX_ANIMATED_DECODED_BYTES);

    let (fallback_bytes, fw, fh, fext, flight) =
        transcode_icon_preserving_animation_with_budget(&large_gif, 64).unwrap();
    assert_eq!((fext, fw, fh), ("webp", 128, 128));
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
    upsert_image_record(
        &remote,
        &ImageCacheRecord {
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
        },
    )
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
    assert_eq!((db_row.width, db_row.height), (128, 128));
    assert_eq!(db_row.light_backdrop, Some(true));
    assert_eq!(db_row.etag.as_deref(), Some("\"legacy\""));
    assert!(db_row.rel_path.ends_with(".gif"));
}

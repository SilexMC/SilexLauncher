//! 远程元数据与图标缓存模块（SQLite 元数据索引 + 磁盘 128x128 WebP 图标管线）。
//!
//! - `schema`：`remote_cache.db` 的版本化 SQLite Schema（严格禁止存图片二进制 BLOB）；
//! - `types`：公共缓存条目、统计与淘汰报告类型；
//! - `metadata`：[`RemoteCache`] 的 SWR 查询与记录 CRUD；
//! - `eviction`：[`RemoteCache`] 的全局 LRU 配额淘汰、全量清理与孤儿文件回收；
//! - `image_codec`：图标哈希摘要、WebP 转码、透明底色检测与原子落盘；
//! - `image`：[`ImageCache`] 的单飞去重、信号量限流与候选镜像回退。

pub mod eviction;
pub mod image;
pub mod image_codec;
pub mod metadata;
pub mod schema;
pub mod types;

pub use image::{
    CachedImage, DEFAULT_IMAGE_CONCURRENCY, DEFAULT_IMAGE_REQUEST_TIMEOUT, DEFAULT_IMAGE_SOFT_TTL,
    ImageCache, UrlCandidateResolver,
};
pub use image_codec::{
    ANIMATED_ICON_MAX_DIMENSION, ANIMATED_ICON_MAX_FRAMES, ICON_MAX_DIMENSION,
    MAX_ANIMATED_DECODED_BYTES, MAX_REENCODED_ANIMATED_BYTES, icon_needs_light_backdrop,
    transcode_icon_preserving_animation, transcode_icon_preserving_animation_with_backdrop,
    transcode_icon_to_webp_128, transcode_icon_to_webp_128_with_backdrop, url_hash,
};
pub use metadata::RemoteCache;
pub use schema::REMOTE_CACHE_SCHEMA_VERSION;
pub use types::{
    CacheLookup, CacheStats, DEFAULT_MAX_CACHE_BYTES, EvictionReport, ImageCacheRecord,
    MetadataEntry,
};

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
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

    #[test]
    fn metadata_swr_304_stats_and_clear() {
        let tmp = TempDirGuard::new("meta_swr");
        let cache = RemoteCache::open_in_memory(tmp.path().join("images"), DEFAULT_MAX_CACHE_BYTES)
            .unwrap();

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

        // 刚写入 -> Fresh
        let fresh = cache
            .get_metadata("modrinth:project:sodium", Duration::from_secs(300))
            .unwrap();
        assert!(fresh.is_fresh());
        let entry = fresh.into_value().unwrap();
        assert_eq!(entry.payload, payload);
        assert_eq!(entry.etag.as_deref(), Some("\"etag-v1\""));
        assert_eq!(entry.size_bytes, payload.len() as u64);

        // 将 fetched_at 回拨至 600 秒前 -> Stale
        let now = unix_timestamp_secs();
        cache
            .set_metadata_timestamps("modrinth:project:sodium", now - 600, now - 600)
            .unwrap();
        let stale = cache
            .get_metadata("modrinth:project:sodium", Duration::from_secs(300))
            .unwrap();
        assert!(stale.is_stale());

        // HTTP 304 续期 -> 恢复 Fresh，并更新 ETag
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

        // 统计检查
        let stats = cache.stats().unwrap();
        assert_eq!(stats.metadata_count, 1);
        assert_eq!(stats.metadata_bytes, payload.len() as u64);
        assert_eq!(stats.total_bytes, payload.len() as u64);

        // 清空检查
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
        // 预算设为 120 字节，每条 50 字节 -> 最多保留 2 条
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

        // 写入第 3 条（总计 150 > 120），应自动淘汰最旧的 k1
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
    fn transcode_icon_resizes_256_png_to_128_webp() {
        let png = make_png_bytes(256, 256);
        let (webp, width, height) = transcode_icon_to_webp_128(&png).unwrap();

        assert!(width <= ICON_MAX_DIMENSION && height <= ICON_MAX_DIMENSION);
        assert_eq!((width, height), (128, 128));
        // 验证 RIFF....WEBP 文件头并可被 image 库解码回 WebP
        assert!(webp.len() >= 12);
        assert_eq!(&webp[0..4], b"RIFF");
        assert_eq!(&webp[8..12], b"WEBP");
        let decoded = ::image::load_from_memory_with_format(&webp, ImageFormat::WebP).unwrap();
        assert_eq!(decoded.width(), 128);
        assert_eq!(decoded.height(), 128);

        // 非正方形保持纵横比：256x128 -> 128x64
        let rect_png = make_png_bytes(256, 128);
        let (_, rw, rh) = transcode_icon_to_webp_128(&rect_png).unwrap();
        assert_eq!((rw, rh), (128, 64));
    }

    #[test]
    fn icon_needs_light_backdrop_distinguishes_opaque_rounded_and_cutout_icons() {
        // 1. 完全不透明图片 -> false
        let opaque = make_png_bytes(64, 64);
        assert!(!icon_needs_light_backdrop(&opaque));

        // 2. 仅四角透明的圆角方形图标 -> false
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

        // 3. 透明背景镂空图标（如中心卷轴/圆环） -> true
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

        let remote_cache = Arc::new(
            RemoteCache::open(db_path, images_dir.clone(), DEFAULT_MAX_CACHE_BYTES).unwrap(),
        );
        let image_cache = ImageCache::new(
            Arc::clone(&remote_cache),
            reqwest::Client::new(),
            ImageCache::default_url_resolver(),
        );

        // 1. 拉取并落盘
        let cached_a = image_cache
            .fetch_and_cache(&url_a, CancellationToken::new())
            .await
            .unwrap();
        assert_eq!((cached_a.width, cached_a.height), (128, 128));
        assert!(cached_a.path.is_file());

        // 校验数据库中仅存 rel_path 且路径匹配 <images_dir>/<rel_path>
        let record_a = remote_cache
            .get_image_record(&cached_a.url_hash)
            .unwrap()
            .unwrap();
        let expected_rel = format!("{}/{}.webp", &cached_a.url_hash[..2], cached_a.url_hash);
        assert_eq!(record_a.rel_path, expected_rel);
        assert_eq!(record_a.etag.as_deref(), Some("\"img-etag-a\""));
        assert_eq!(images_dir.join(&record_a.rel_path), cached_a.path);

        // 2. 命中 Fresh
        let lookup = image_cache.get_cached_image(&url_a).unwrap();
        assert!(lookup.is_fresh());

        // 3. 手动删除磁盘文件 -> get_cached_image 应自愈返回 Miss 并清理 DB 记录
        fs::remove_file(&cached_a.path).unwrap();
        assert!(image_cache.get_cached_image(&url_a).unwrap().is_miss());
        assert!(
            remote_cache
                .get_image_record(&cached_a.url_hash)
                .unwrap()
                .is_none()
        );

        // 4. 测试非破坏性刷新：先缓存 icon-a，再对失败 URL 不删除旧文件
        let cached_a2 = image_cache
            .fetch_and_cache(&url_a, CancellationToken::new())
            .await
            .unwrap();
        assert!(cached_a2.path.is_file());

        // 使用指向 404 的 resolver 触发刷新失败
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
        // 旧缓存文件与数据库记录必须完好无损
        assert!(cached_a2.path.is_file());
        assert!(image_cache.get_cached_image(&url_a).unwrap().is_fresh());

        // 5. 测试孤儿文件清理
        let orphan_path = images_dir.join("ff").join("orphan.webp");
        fs::create_dir_all(orphan_path.parent().unwrap()).unwrap();
        fs::write(&orphan_path, b"orphan").unwrap();
        let cleaned = remote_cache.cleanup_orphan_image_files().unwrap();
        assert_eq!(cleaned, 1);
        assert!(!orphan_path.exists());

        // 6. 测试带预算的 LRU 淘汰同时删除磁盘文件
        let tiny_dir = tmp.path().join("tiny_images");
        let tiny_budget = cached_a2.size_bytes + 16;
        let tiny_remote =
            Arc::new(RemoteCache::open_in_memory(tiny_dir.clone(), tiny_budget).unwrap());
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

        // 写入第 2 张图超出 tiny_budget，应淘汰 img1 并删除其磁盘文件
        let img2 = tiny_images
            .fetch_and_cache(&url_b, CancellationToken::new())
            .await
            .unwrap();
        assert!(!img1.path.exists());
        assert!(img2.path.is_file());
        assert!(tiny_images.get_cached_image(&url_a).unwrap().is_miss());
        assert!(tiny_images.get_cached_image(&url_b).unwrap().is_fresh());
    }

    fn make_animated_gif_bytes(
        width: u32,
        height: u32,
        frame_count: usize,
        delay_ms: u32,
    ) -> Vec<u8> {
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

        // 生成透明背景镂空图标（light_backdrop 应为 true）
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

        // 手工构造 v1 Schema 数据库与存量记录（不含 light_backdrop 列）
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

        // 用 RemoteCache::open 打开，验证自动幂等迁移至 v2 且存量行 light_backdrop 为 None
        let remote = Arc::new(
            RemoteCache::open(db_path.clone(), images_dir.clone(), DEFAULT_MAX_CACHE_BYTES)
                .unwrap(),
        );
        assert_eq!(remote.schema_version().unwrap(), 2);
        let before = remote.get_image_record(&hash).unwrap().unwrap();
        assert_eq!(before.light_backdrop, None);

        // 首次命中应惰性计算并回写 light_backdrop = Some(true)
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

        // 再次重新打开数据库验证迁移幂等且持久化值保留
        let remote_reopened =
            RemoteCache::open(db_path, images_dir, DEFAULT_MAX_CACHE_BYTES).unwrap();
        assert_eq!(remote_reopened.schema_version().unwrap(), 2);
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
    fn animated_icon_budget_resizes_subsamples_and_degrades_when_oversized() {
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

        // 2. 超预算大动图（256x256x36 帧，每帧 50ms，总时长 1800ms）应缩放到 128x128、抽帧到 <= 24 帧并保持总时长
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
        assert!(decoded_frames.len() >= 2);
        assert!(decoded_frames.len() <= ANIMATED_ICON_MAX_FRAMES);
        let decoded_rgba_bytes = (nw as usize) * (nh as usize) * 4 * decoded_frames.len();
        assert!(decoded_rgba_bytes <= MAX_ANIMATED_DECODED_BYTES);

        let total_ms: u128 = decoded_frames
            .iter()
            .map(|f| Duration::from(f.delay()).as_millis())
            .sum();
        // 原总时长 36 * 50 = 1800ms，GIF 10ms 粒度量化后应在合理误差范围内
        assert!(
            (1700..=1900).contains(&total_ms),
            "expected preserved total duration near 1800ms, got {total_ms}ms"
        );

        // 3. 重编码结果超过落盘上限时应自动降级为 128x128 静态 WebP
        let (fallback_bytes, fw, fh, fext, flight) =
            crate::cache::image_codec::transcode_icon_preserving_animation_with_budget(
                &large_gif, 64,
            )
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
        let remote = Arc::new(
            RemoteCache::open_in_memory(images_dir.clone(), DEFAULT_MAX_CACHE_BYTES).unwrap(),
        );

        let source_url = "https://cdn.modrinth.com/data/prominence/icon.webp";
        let hash = url_hash(source_url);
        let old_rel = format!("{}/{}.webp", &hash[..2], hash);
        let old_abs = images_dir.join(&old_rel);
        fs::create_dir_all(old_abs.parent().unwrap()).unwrap();

        // 模拟改造前遗留的 256x256x30 帧超尺寸动图落在 .webp 路径下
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

        // 扩展名由 .webp 变为 .gif 后，旧 .webp 文件应已被清理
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
}

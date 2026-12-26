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
    ICON_MAX_DIMENSION, icon_needs_light_backdrop, transcode_icon_to_webp_128, url_hash,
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
}

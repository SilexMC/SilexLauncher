//! 远程元数据缓存集成测试：SWR/304、LRU 淘汰、Schema v2->v3 迁移、自适应压缩、损坏自愈与负缓存。

use std::collections::HashSet;
use std::fs;
use std::time::Duration;

use rusqlite::{Connection, params};
use silex_content::cache::{
    CacheStats, DEFAULT_MAX_CACHE_BYTES, ImageCacheRecord, MAX_VERSIONS_ENTRIES, MetadataWriteItem,
    REMOTE_CACHE_SCHEMA_VERSION, RemoteCache, SOFT_TTL_HASH_MISS,
};
use silex_content::test_support::{
    ENCODING_PLAIN_UTF8, ENCODING_RAW_DEFLATE, lock_read_conn, lock_write_conn,
    unix_timestamp_secs, upsert_image_record,
};

use crate::integration::common::{TempDirGuard, make_incompressible_utf8, set_metadata_timestamps};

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
    set_metadata_timestamps(&cache, "modrinth:project:sodium", now - 600, now - 600);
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
    assert_eq!(cache.stats().unwrap(), CacheStats::default());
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
    set_metadata_timestamps(&cache, "k1", now - 300, now - 300);
    set_metadata_timestamps(&cache, "k2", now - 100, now - 100);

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

    let total = MAX_VERSIONS_ENTRIES + 12;
    for i in 0..total {
        let key = format!("modrinth:versions:proj_{i:03}");
        cache
            .put_metadata(&key, "modrinth:versions", "[]", None, None)
            .unwrap();
        set_metadata_timestamps(&cache, &key, 1_000_000 + i as i64, 1_000_000 + i as i64);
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

    let now = unix_timestamp_secs();
    for (k, cat, val, age) in [
        ("s_old", "modrinth:search", "old", 8 * 86_400),
        ("s_fresh", "modrinth:search", "fresh", 2 * 86_400),
        ("p_old", "modrinth:project", "old", 31 * 86_400),
        ("p_fresh", "modrinth:project", "fresh", 10 * 86_400),
    ] {
        cache.put_metadata(k, cat, val, None, None).unwrap();
        set_metadata_timestamps(&cache, k, now - age, now - age);
    }

    assert!(cache.prune_expired_metadata().unwrap() >= 3);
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
    let cache = RemoteCache::open_in_memory(images_dir.clone(), 500)
        .unwrap()
        .with_category_budgets(100, 120);

    let meta_body = "m".repeat(60);
    cache
        .put_metadata("m1", "test", &meta_body, None, None)
        .unwrap();
    let now = unix_timestamp_secs();
    set_metadata_timestamps(&cache, "m1", now - 200, now - 200);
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

    let p1 = images_dir.join("aa/img1.webp");
    let p2 = images_dir.join("bb/img2.webp");
    fs::create_dir_all(p1.parent().unwrap()).unwrap();
    fs::create_dir_all(p2.parent().unwrap()).unwrap();
    fs::write(&p1, vec![1u8; 70]).unwrap();
    fs::write(&p2, vec![2u8; 70]).unwrap();

    for (hash, url, rel, ts) in [
        (
            "aa_hash",
            "https://example.test/1.webp",
            "aa/img1.webp",
            now - 300,
        ),
        (
            "bb_hash",
            "https://example.test/2.webp",
            "bb/img2.webp",
            now,
        ),
    ] {
        upsert_image_record(
            &cache,
            &ImageCacheRecord {
                url_hash: hash.to_owned(),
                source_url: url.to_owned(),
                rel_path: rel.to_owned(),
                width: 64,
                height: 64,
                size_bytes: 70,
                etag: None,
                fetched_at: ts,
                last_accessed_at: ts,
                light_backdrop: Some(false),
            },
        )
        .unwrap();
    }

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
fn schema_v2_to_v3_migration_adds_columns_index_prunes_versions_and_vacuums() {
    let tmp = TempDirGuard::new("v2_to_v3");
    let db_path = tmp.path().join("remote_cache.db");
    let images_dir = tmp.path().join("images");
    fs::create_dir_all(&images_dir).unwrap();

    let now = unix_timestamp_secs();
    let big_versions_payload = make_incompressible_utf8(24 * 1024, 0x517C_C1B7_2722_0A95);

    {
        let conn = Connection::open(&db_path).unwrap();
        conn.execute_batch(
            r#"
            PRAGMA auto_vacuum = INCREMENTAL;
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
            CREATE INDEX idx_metadata_cache_category ON metadata_cache(category);
            CREATE INDEX idx_metadata_cache_last_accessed ON metadata_cache(last_accessed_at);
            CREATE TABLE image_cache (
                url_hash TEXT PRIMARY KEY,
                source_url TEXT NOT NULL,
                rel_path TEXT NOT NULL,
                width INTEGER NOT NULL,
                height INTEGER NOT NULL,
                size_bytes INTEGER NOT NULL,
                etag TEXT,
                fetched_at INTEGER NOT NULL,
                last_accessed_at INTEGER NOT NULL,
                light_backdrop INTEGER
            );
            CREATE INDEX idx_image_cache_last_accessed ON image_cache(last_accessed_at);
            PRAGMA user_version = 2;
            "#,
        )
        .unwrap();

        for i in 0..16 {
            conn.execute(
                "INSERT INTO metadata_cache VALUES (?1, 'modrinth:versions', ?2, NULL, NULL, ?3, ?3, ?4)",
                params![
                    format!("modrinth:versions:proj_{i}"),
                    big_versions_payload,
                    now,
                    big_versions_payload.len() as i64
                ],
            )
            .unwrap();
        }
        let project_payload = r#"{"id":"sodium","title":"Sodium"}"#;
        conn.execute(
            "INSERT INTO metadata_cache VALUES (?1, 'modrinth:project', ?2, '\"v2\"', NULL, ?3, ?3, ?4)",
            params!["modrinth:project:sodium", project_payload, now, project_payload.len() as i64],
        )
        .unwrap();
    }

    let size_before = fs::metadata(&db_path).unwrap().len();
    assert!(
        size_before > 300 * 1024,
        "expected v2 db > 300 KiB before migration, got {size_before}"
    );

    let cache = RemoteCache::open(db_path.clone(), images_dir, DEFAULT_MAX_CACHE_BYTES).unwrap();
    assert_eq!(cache.schema_version().unwrap(), 3);
    assert!(
        cache
            .get_metadata("modrinth:versions:proj_0", Duration::from_secs(600))
            .unwrap()
            .is_miss()
    );
    let project = cache
        .get_metadata("modrinth:project:sodium", Duration::from_secs(600))
        .unwrap()
        .into_value()
        .unwrap();
    assert_eq!(project.payload, r#"{"id":"sodium","title":"Sodium"}"#);
    assert_eq!(project.raw_size_bytes, project.size_bytes);
    assert_eq!(project.etag.as_deref(), Some("\"v2\""));

    {
        let conn = lock_read_conn(&cache).unwrap();
        let mut stmt = conn.prepare("PRAGMA table_info(metadata_cache)").unwrap();
        let cols: HashSet<String> = stmt
            .query_map([], |row| row.get::<_, String>(1))
            .unwrap()
            .map(|r| r.unwrap())
            .collect();
        for expected in ["encoding", "raw_size_bytes", "hit_count", "pinned"] {
            assert!(cols.contains(expected), "missing column {expected}");
        }
        let mut idx_stmt = conn.prepare("PRAGMA index_list(metadata_cache)").unwrap();
        let indexes: HashSet<String> = idx_stmt
            .query_map([], |row| row.get::<_, String>(1))
            .unwrap()
            .map(|r| r.unwrap())
            .collect();
        assert!(indexes.contains("idx_metadata_cache_cat_lru"));
    }

    drop(cache);
    let size_after = fs::metadata(&db_path).unwrap().len();
    assert!(
        size_after < size_before / 4,
        "expected db file to shrink via VACUUM: before={size_before}, after={size_after}"
    );
}

#[test]
fn adaptive_compression_handles_small_compressible_and_incompressible_payloads() {
    let tmp = TempDirGuard::new("adaptive_codec");
    let cache =
        RemoteCache::open_in_memory(tmp.path().join("images"), DEFAULT_MAX_CACHE_BYTES).unwrap();

    let small = "s".repeat(512);
    let compressible = format!(r#"{{"versions":[{}]}}"#, r#"{"id":"v1"},"#.repeat(300));
    let incompressible = make_incompressible_utf8(4096, 0x517C_C1B7_2722_0A95);

    cache
        .put_metadata("k_small", "modrinth:project", &small, None, None)
        .unwrap();
    cache
        .put_metadata("k_comp", "modrinth:versions", &compressible, None, None)
        .unwrap();
    cache
        .put_metadata("k_rand", "modrinth:project", &incompressible, None, None)
        .unwrap();

    {
        let conn = lock_read_conn(&cache).unwrap();
        let inspect = |key: &str| -> (i64, i64, i64, String) {
            conn.query_row(
                "SELECT encoding, size_bytes, raw_size_bytes, typeof(payload) FROM metadata_cache WHERE cache_key = ?1",
                params![key],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
            )
            .unwrap()
        };
        assert_eq!(
            inspect("k_small"),
            (
                ENCODING_PLAIN_UTF8,
                small.len() as i64,
                small.len() as i64,
                "text".to_owned()
            )
        );
        let (enc_c, sz_c, raw_c, ty_c) = inspect("k_comp");
        assert_eq!(
            (enc_c, raw_c, ty_c.as_str()),
            (ENCODING_RAW_DEFLATE, compressible.len() as i64, "blob")
        );
        assert!(
            sz_c < raw_c,
            "expected compressed size {sz_c} < raw {raw_c}"
        );
        assert_eq!(
            inspect("k_rand"),
            (
                ENCODING_PLAIN_UTF8,
                incompressible.len() as i64,
                incompressible.len() as i64,
                "text".to_owned()
            )
        );
    }

    for (k, expected) in [
        ("k_small", &small),
        ("k_comp", &compressible),
        ("k_rand", &incompressible),
    ] {
        let entry = cache
            .get_metadata(k, Duration::from_secs(60))
            .unwrap()
            .into_value()
            .unwrap();
        assert_eq!(&entry.payload, expected);
        assert_eq!(entry.raw_size_bytes, expected.len() as u64);
    }
}

#[test]
fn corrupted_deflate_blob_self_heals_on_read() {
    let tmp = TempDirGuard::new("corrupt_blob");
    let cache =
        RemoteCache::open_in_memory(tmp.path().join("images"), DEFAULT_MAX_CACHE_BYTES).unwrap();

    let now = unix_timestamp_secs();
    let garbage: &[u8] = &[0xFF, 0x00, 0xDE, 0xAD, 0xBE, 0xEF, 0x13, 0x37];
    {
        let conn = lock_write_conn(&cache).unwrap();
        conn.execute(
            r#"
            INSERT INTO metadata_cache (
                cache_key, category, payload, etag, last_modified,
                fetched_at, last_accessed_at, size_bytes, encoding, raw_size_bytes
            ) VALUES (?1, 'modrinth:project', ?2, NULL, NULL, ?3, ?3, ?4, 1, 2048)
            "#,
            params!["k_corrupt", garbage, now, garbage.len() as i64],
        )
        .unwrap();
    }

    assert!(
        cache
            .get_metadata("k_corrupt", Duration::from_secs(600))
            .unwrap()
            .is_miss()
    );
    let remaining: i64 = {
        let conn = lock_read_conn(&cache).unwrap();
        conn.query_row(
            "SELECT COUNT(*) FROM metadata_cache WHERE cache_key = 'k_corrupt'",
            [],
            |row| row.get(0),
        )
        .unwrap()
    };
    assert_eq!(remaining, 0);
}

#[test]
fn peek_metadata_meta_returns_fresh_stale_miss_without_updating_lru() {
    let tmp = TempDirGuard::new("peek_meta");
    let cache =
        RemoteCache::open_in_memory(tmp.path().join("images"), DEFAULT_MAX_CACHE_BYTES).unwrap();

    assert!(
        cache
            .peek_metadata_meta("missing", Duration::from_secs(300))
            .unwrap()
            .is_miss()
    );
    cache
        .put_metadata(
            "k_peek",
            "modrinth:project",
            &"z".repeat(4096),
            Some("\"etag-1\""),
            Some("Thu, 02 Jan 2025 00:00:00 GMT"),
        )
        .unwrap();

    let now = unix_timestamp_secs();
    let fixed_accessed = now - 120;
    set_metadata_timestamps(&cache, "k_peek", now - 30, fixed_accessed);

    let meta = cache
        .peek_metadata_meta("k_peek", Duration::from_secs(300))
        .unwrap()
        .into_value()
        .unwrap();
    assert_eq!(meta.fetched_at, now - 30);
    assert_eq!(meta.etag.as_deref(), Some("\"etag-1\""));
    assert_eq!(
        meta.last_modified.as_deref(),
        Some("Thu, 02 Jan 2025 00:00:00 GMT")
    );

    let accessed_after: i64 = {
        let conn = lock_read_conn(&cache).unwrap();
        conn.query_row(
            "SELECT last_accessed_at FROM metadata_cache WHERE cache_key = 'k_peek'",
            [],
            |row| row.get(0),
        )
        .unwrap()
    };
    assert_eq!(accessed_after, fixed_accessed);

    set_metadata_timestamps(&cache, "k_peek", now - 600, fixed_accessed);
    assert!(
        cache
            .peek_metadata_meta("k_peek", Duration::from_secs(300))
            .unwrap()
            .is_stale()
    );
}

#[test]
fn put_metadata_batch_writes_atomically_and_reads_back() {
    let tmp = TempDirGuard::new("batch_write");
    let cache =
        RemoteCache::open_in_memory(tmp.path().join("images"), DEFAULT_MAX_CACHE_BYTES).unwrap();

    let big_payload = "batch-json-entry,".repeat(200);
    let items = [
        MetadataWriteItem {
            key: "modrinth:project:p1",
            category: "modrinth:project",
            payload: r#"{"id":"p1"}"#,
            etag: Some("\"e1\""),
            last_modified: None,
        },
        MetadataWriteItem {
            key: "modrinth:project:p2",
            category: "modrinth:project",
            payload: &big_payload,
            etag: None,
            last_modified: Some("Fri, 03 Jan 2025 00:00:00 GMT"),
        },
    ];
    cache.put_metadata_batch(&items).unwrap();

    assert_eq!(cache.stats().unwrap().metadata_count, 2);
    let p1 = cache
        .get_metadata("modrinth:project:p1", Duration::from_secs(60))
        .unwrap()
        .into_value()
        .unwrap();
    assert_eq!(p1.payload, r#"{"id":"p1"}"#);
    assert_eq!(p1.etag.as_deref(), Some("\"e1\""));

    let p2 = cache
        .get_metadata("modrinth:project:p2", Duration::from_secs(60))
        .unwrap()
        .into_value()
        .unwrap();
    assert_eq!(p2.payload, big_payload);
    assert!(p2.size_bytes < p2.raw_size_bytes);
}

#[test]
fn hash_miss_negative_cache_hits_expires_and_prunes() {
    let tmp = TempDirGuard::new("hash_miss");
    let cache =
        RemoteCache::open_in_memory(tmp.path().join("images"), DEFAULT_MAX_CACHE_BYTES).unwrap();

    let h1 = "a".repeat(40);
    let h2 = "b".repeat(40);
    assert!(!cache.is_hash_miss("sha1", &h1).unwrap());

    cache.put_hash_miss("SHA1", &h1).unwrap();
    assert!(
        cache
            .is_hash_miss("sha1", &h1.to_ascii_uppercase())
            .unwrap()
    );
    cache
        .put_hash_misses_batch("sha1", std::slice::from_ref(&h2))
        .unwrap();
    assert!(cache.is_hash_miss("sha1", &h2).unwrap());

    let now = unix_timestamp_secs();
    let k1 = RemoteCache::hash_miss_cache_key("sha1", &h1);
    let k2 = RemoteCache::hash_miss_cache_key("sha1", &h2);
    set_metadata_timestamps(&cache, &k1, now - 7 * 3600, now - 7 * 3600);
    assert!(!cache.is_hash_miss("sha1", &h1).unwrap());
    assert_eq!(cache.prune_expired_metadata().unwrap(), 0);

    set_metadata_timestamps(&cache, &k1, now - 13 * 3600, now - 13 * 3600);
    assert_eq!(cache.prune_expired_metadata().unwrap(), 1);
    assert!(
        cache
            .peek_metadata_meta(&k1, SOFT_TTL_HASH_MISS)
            .unwrap()
            .is_miss()
    );
    assert!(
        cache
            .peek_metadata_meta(&k2, SOFT_TTL_HASH_MISS)
            .unwrap()
            .is_fresh()
    );
}

//! Stage 1 远程缓存单元测试：Schema v2->v3 迁移、自适应压缩、损坏自愈、轻量预检、批量写入与短时负缓存。

use std::collections::HashSet;
use std::fs;
use std::time::Duration;

use rusqlite::{Connection, params};

use super::*;
use crate::cache::codec::{ENCODING_PLAIN_UTF8, ENCODING_RAW_DEFLATE};
use crate::cache::schema::unix_timestamp_secs;

fn make_incompressible_utf8(min_bytes: usize) -> String {
    let mut state: u64 = 0x517C_C1B7_2722_0A95;
    let mut next_u32 = || -> u32 {
        state = state
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (state >> 32) as u32
    };
    let mut out = String::with_capacity(min_bytes + 4);
    while out.len() < min_bytes {
        // 混合 1/2/3/4 字节 UTF-8 码点，使输出均匀覆盖 ~240 种不同字节值，接近最大字节熵
        let bucket = next_u32() % 10;
        let code = match bucket {
            0..=5 => 0x0001 + (next_u32() % 0x007F),
            6..=7 => 0x0080 + (next_u32() % (0x07FF - 0x0080)),
            8 => 0x0800 + (next_u32() % (0xD7FF - 0x0800)),
            _ => 0x1_0000 + (next_u32() % (0x10_FFFF - 0x1_0000)),
        };
        if let Some(ch) = char::from_u32(code) {
            out.push(ch);
        }
    }
    out
}

#[test]
fn schema_v2_to_v3_migration_adds_columns_index_prunes_versions_and_vacuums() {
    let tmp = TempDirGuard::new("v2_to_v3");
    let db_path = tmp.path().join("remote_cache.db");
    let images_dir = tmp.path().join("images");
    fs::create_dir_all(&images_dir).unwrap();

    let now = unix_timestamp_secs();
    let big_versions_payload = make_incompressible_utf8(24 * 1024);

    // 构造 v2 既有数据库，包含多条膨胀的 modrinth:versions 与一条 modrinth:project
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
            params![
                "modrinth:project:sodium",
                project_payload,
                now,
                project_payload.len() as i64
            ],
        )
        .unwrap();
    }

    let size_before = fs::metadata(&db_path).unwrap().len();
    assert!(
        size_before > 300 * 1024,
        "expected v2 db > 300 KiB before migration, got {size_before}"
    );

    // 打开时自动迁移至 v3、清空 modrinth:versions 并执行全量 VACUUM
    let cache = RemoteCache::open(db_path.clone(), images_dir, DEFAULT_MAX_CACHE_BYTES).unwrap();
    assert_eq!(cache.schema_version().unwrap(), 3);

    // 验证旧 modrinth:versions 全部被删除，而 modrinth:project 保留且 raw_size_bytes 已回填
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

    // 验证新增列与分类 LRU 复合索引存在
    {
        let conn = cache.lock_read_conn().unwrap();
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

    // 验证 VACUUM 后物理文件体积显著回缩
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

    // 1. < 1024 字节存明文 (encoding = 0)
    let small = "s".repeat(512);
    cache
        .put_metadata("k_small", "modrinth:project", &small, None, None)
        .unwrap();

    // 2. >= 1024 字节高重复 JSON 存 Deflate BLOB (encoding = 1, size_bytes < raw_size_bytes)
    let compressible = format!(r#"{{"versions":[{}]}}"#, r#"{"id":"v1"},"#.repeat(300));
    cache
        .put_metadata("k_comp", "modrinth:versions", &compressible, None, None)
        .unwrap();

    // 3. >= 1024 字节高熵不可压缩数据回退明文 (encoding = 0)
    let incompressible = make_incompressible_utf8(4096);
    cache
        .put_metadata("k_rand", "modrinth:project", &incompressible, None, None)
        .unwrap();

    // 检查底层 SQLite 存储列
    {
        let conn = cache.lock_read_conn().unwrap();
        let inspect = |key: &str| -> (i64, i64, i64, String) {
            conn.query_row(
                "SELECT encoding, size_bytes, raw_size_bytes, typeof(payload) FROM metadata_cache WHERE cache_key = ?1",
                params![key],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
            )
            .unwrap()
        };

        let (enc_s, sz_s, raw_s, ty_s) = inspect("k_small");
        assert_eq!(enc_s, ENCODING_PLAIN_UTF8);
        assert_eq!(sz_s, small.len() as i64);
        assert_eq!(raw_s, small.len() as i64);
        assert_eq!(ty_s, "text");

        let (enc_c, sz_c, raw_c, ty_c) = inspect("k_comp");
        assert_eq!(enc_c, ENCODING_RAW_DEFLATE);
        assert_eq!(raw_c, compressible.len() as i64);
        assert!(
            sz_c < raw_c,
            "expected compressed size {sz_c} < raw {raw_c}"
        );
        assert_eq!(ty_c, "blob");

        let (enc_r, sz_r, raw_r, ty_r) = inspect("k_rand");
        assert_eq!(enc_r, ENCODING_PLAIN_UTF8);
        assert_eq!(sz_r, incompressible.len() as i64);
        assert_eq!(raw_r, incompressible.len() as i64);
        assert_eq!(ty_r, "text");
    }

    // 全部可透明无损读回
    let small_entry = cache
        .get_metadata("k_small", Duration::from_secs(60))
        .unwrap()
        .into_value()
        .unwrap();
    assert_eq!(small_entry.payload, small);
    assert_eq!(small_entry.raw_size_bytes, small.len() as u64);

    let comp_entry = cache
        .get_metadata("k_comp", Duration::from_secs(60))
        .unwrap()
        .into_value()
        .unwrap();
    assert_eq!(comp_entry.payload, compressible);
    assert_eq!(comp_entry.raw_size_bytes, compressible.len() as u64);
    assert!(comp_entry.size_bytes < comp_entry.raw_size_bytes);

    let rand_entry = cache
        .get_metadata("k_rand", Duration::from_secs(60))
        .unwrap()
        .into_value()
        .unwrap();
    assert_eq!(rand_entry.payload, incompressible);
    assert_eq!(rand_entry.raw_size_bytes, incompressible.len() as u64);
}

#[test]
fn corrupted_deflate_blob_self_heals_on_read() {
    let tmp = TempDirGuard::new("corrupt_blob");
    let cache =
        RemoteCache::open_in_memory(tmp.path().join("images"), DEFAULT_MAX_CACHE_BYTES).unwrap();

    let now = unix_timestamp_secs();
    let garbage: &[u8] = &[0xFF, 0x00, 0xDE, 0xAD, 0xBE, 0xEF, 0x13, 0x37];
    {
        let conn = cache.lock_write_conn().unwrap();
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

    let lookup = cache
        .get_metadata("k_corrupt", Duration::from_secs(600))
        .unwrap();
    assert!(lookup.is_miss());

    // 确认损坏行已被自动删除
    let remaining: i64 = {
        let conn = cache.lock_read_conn().unwrap();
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
    cache
        .set_metadata_timestamps("k_peek", now - 30, fixed_accessed)
        .unwrap();

    let fresh = cache
        .peek_metadata_meta("k_peek", Duration::from_secs(300))
        .unwrap();
    assert!(fresh.is_fresh());
    let meta = fresh.into_value().unwrap();
    assert_eq!(meta.fetched_at, now - 30);
    assert_eq!(meta.etag.as_deref(), Some("\"etag-1\""));
    assert_eq!(
        meta.last_modified.as_deref(),
        Some("Thu, 02 Jan 2025 00:00:00 GMT")
    );

    // 验证 peek 不修改 last_accessed_at
    let accessed_after: i64 = {
        let conn = cache.lock_read_conn().unwrap();
        conn.query_row(
            "SELECT last_accessed_at FROM metadata_cache WHERE cache_key = 'k_peek'",
            [],
            |row| row.get(0),
        )
        .unwrap()
    };
    assert_eq!(accessed_after, fixed_accessed);

    // 改为超过 soft_ttl -> 应返回 Stale
    cache
        .set_metadata_timestamps("k_peek", now - 600, fixed_accessed)
        .unwrap();
    let stale = cache
        .peek_metadata_meta("k_peek", Duration::from_secs(300))
        .unwrap();
    assert!(stale.is_stale());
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

    // 批量写入
    cache
        .put_hash_misses_batch("sha1", std::slice::from_ref(&h2))
        .unwrap();
    assert!(cache.is_hash_miss("sha1", &h2).unwrap());

    // 超过软过期（6 小时）但未超过硬过期（12 小时）：is_hash_miss 返回 false，但尚未被硬 TTL 清理
    let now = unix_timestamp_secs();
    let k1 = RemoteCache::hash_miss_cache_key("sha1", &h1);
    let k2 = RemoteCache::hash_miss_cache_key("sha1", &h2);
    cache
        .set_metadata_timestamps(&k1, now - 7 * 3600, now - 7 * 3600)
        .unwrap();
    assert!(!cache.is_hash_miss("sha1", &h1).unwrap());
    assert_eq!(cache.prune_expired_metadata().unwrap(), 0);

    // 超过硬过期（12 小时）：被 prune_expired_metadata 清理
    cache
        .set_metadata_timestamps(&k1, now - 13 * 3600, now - 13 * 3600)
        .unwrap();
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

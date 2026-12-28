//! Stage 3 并发与 304 闭环测试：WAL 读写连接分离、内存合并 LRU Touch 与 `ImageCache` 条件请求 304 复用。

use std::fs;
use std::sync::{Arc, Barrier};
use std::thread;
use std::time::Duration;

use rusqlite::params;
use tokio_util::sync::CancellationToken;
use wiremock::matchers::{header, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

use super::*;

#[test]
fn file_mode_wal_read_write_separation_and_concurrent_access() {
    let tmp = TempDirGuard::new("stage3_wal_rw");
    let db_path = tmp.path().join("remote_cache.db");
    let images_dir = tmp.path().join("images");

    let cache = RemoteCache::open(db_path, images_dir, 256 * 1024).unwrap();

    // 1. 验证只读连接已启用 query_only = 1 且拒绝写 SQL
    {
        let read_conn = cache.lock_read_conn().unwrap();
        let query_only: i64 = read_conn
            .query_row("PRAGMA query_only", [], |row| row.get(0))
            .unwrap();
        assert_eq!(query_only, 1);

        let write_attempt = read_conn.execute(
            "DELETE FROM metadata_cache WHERE cache_key = 'nonexistent'",
            [],
        );
        assert!(
            write_attempt.is_err(),
            "read_conn with query_only=ON must reject write statements"
        );
    }

    // 2. 预置初始数据，验证在持有 write_conn 锁期间，只读路径仍可无阻塞完成
    cache
        .put_metadata(
            "modrinth:project:pinned_read",
            CATEGORY_PROJECT,
            r#"{"id":"pinned_read","title":"ReadWhileWriteLocked"}"#,
            Some("\"etag-rw\""),
            None,
        )
        .unwrap();

    {
        let _write_guard = cache.lock_write_conn().unwrap();
        let cache_for_reader = cache.clone();
        let handle = thread::spawn(move || {
            let lookup = cache_for_reader
                .get_metadata("modrinth:project:pinned_read", Duration::from_secs(600))
                .unwrap();
            assert!(lookup.is_fresh());
            let meta = cache_for_reader
                .peek_metadata_meta("modrinth:project:pinned_read", Duration::from_secs(600))
                .unwrap();
            assert!(meta.is_fresh());
            assert_eq!(
                cache_for_reader.schema_version().unwrap(),
                REMOTE_CACHE_SCHEMA_VERSION
            );
        });
        handle.join().unwrap();
    }

    // 3. 多线程并发读 get_metadata 与并发写/淘汰同时进行不报错
    for i in 0..16 {
        cache
            .put_metadata(
                &format!("modrinth:project:seed_{i}"),
                CATEGORY_PROJECT,
                &format!(r#"{{"seed":{i},"pad":"{}"}}"#, "x".repeat(512)),
                None,
                None,
            )
            .unwrap();
    }

    let barrier = Arc::new(Barrier::new(5));
    let mut handles = Vec::new();

    for reader_id in 0..4 {
        let c = cache.clone();
        let b = Arc::clone(&barrier);
        handles.push(thread::spawn(move || {
            b.wait();
            for step in 0..40 {
                let key = format!("modrinth:project:seed_{}", (reader_id + step) % 16);
                let res = c.get_metadata(&key, Duration::from_secs(600)).unwrap();
                assert!(!res.is_miss());
            }
        }));
    }

    {
        let c = cache.clone();
        let b = Arc::clone(&barrier);
        handles.push(thread::spawn(move || {
            b.wait();
            let payload = "w".repeat(4096);
            for step in 0..30 {
                c.put_metadata(
                    &format!("modrinth:search:conc_{step}"),
                    CATEGORY_SEARCH,
                    &payload,
                    None,
                    None,
                )
                .unwrap();
                if step % 5 == 0 {
                    let _ = c.evict_to_budget().unwrap();
                }
            }
        }));
    }

    for h in handles {
        h.join().unwrap();
    }

    // 并发写线程可能已顺手刷盘，此处补刷残余项并验证总热度增量已正确落盘
    let _ = cache.flush_pending_touches().unwrap();
    let total_seed_hits: i64 = {
        let conn = cache.lock_read_conn().unwrap();
        conn.query_row(
            "SELECT COALESCE(SUM(hit_count), 0) FROM metadata_cache WHERE cache_key LIKE 'modrinth:project:seed_%'",
            [],
            |row| row.get(0),
        )
        .unwrap()
    };
    assert_eq!(total_seed_hits, 16 + 4 * 40);
}

#[test]
fn pending_touches_coalesce_in_memory_and_flush_on_demand_write_evict_and_drop() {
    let tmp = TempDirGuard::new("stage3_touches");
    let db_path = tmp.path().join("remote_cache.db");
    let images_dir = tmp.path().join("images");

    let query_hit_and_accessed = |cache: &RemoteCache, key: &str| -> (i64, i64) {
        let conn = cache.lock_read_conn().unwrap();
        conn.query_row(
            "SELECT hit_count, last_accessed_at FROM metadata_cache WHERE cache_key = ?1",
            params![key],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap()
    };

    let cache =
        RemoteCache::open(db_path.clone(), images_dir.clone(), DEFAULT_MAX_CACHE_BYTES).unwrap();

    cache
        .put_metadata("k_flush", CATEGORY_PROJECT, r#"{"a":1}"#, None, None)
        .unwrap();
    let old_ts = unix_timestamp_secs() - 600;
    cache
        .set_metadata_timestamps("k_flush", old_ts, old_ts)
        .unwrap();

    // 1. 连续命中 5 次，未刷盘前 SQLite 中 hit_count 与 last_accessed_at 不应被立即写盘
    for _ in 0..5 {
        let hit = cache
            .get_metadata("k_flush", Duration::from_secs(3600))
            .unwrap();
        assert!(hit.is_fresh());
    }
    let (hits_before, accessed_before) = query_hit_and_accessed(&cache, "k_flush");
    assert_eq!(hits_before, 1);
    assert_eq!(accessed_before, old_ts);

    // 显式刷盘后应批量合并写入 hit_count = 1 + 5 = 6 且 last_accessed_at 前移
    let updated = cache.flush_pending_touches().unwrap();
    assert_eq!(updated, 1);
    let (hits_after, accessed_after) = query_hit_and_accessed(&cache, "k_flush");
    assert_eq!(hits_after, 6);
    assert!(accessed_after > old_ts);
    // 队列已空，再次刷盘返回 0
    assert_eq!(cache.flush_pending_touches().unwrap(), 0);

    // 2. put_metadata 自动触发顺手刷盘
    for _ in 0..3 {
        let _ = cache
            .get_metadata("k_flush", Duration::from_secs(3600))
            .unwrap();
    }
    assert_eq!(query_hit_and_accessed(&cache, "k_flush").0, 6);
    cache
        .put_metadata("k_other", CATEGORY_PROJECT, r#"{"b":2}"#, None, None)
        .unwrap();
    assert_eq!(query_hit_and_accessed(&cache, "k_flush").0, 9);

    // 3. evict_to_budget 自动触发顺手刷盘
    for _ in 0..2 {
        let _ = cache
            .get_metadata("k_flush", Duration::from_secs(3600))
            .unwrap();
    }
    assert_eq!(query_hit_and_accessed(&cache, "k_flush").0, 9);
    let _ = cache.evict_to_budget().unwrap();
    assert_eq!(query_hit_and_accessed(&cache, "k_flush").0, 11);

    // 4. 实例 Drop 时尽力自动刷盘
    for _ in 0..4 {
        let _ = cache
            .get_metadata("k_flush", Duration::from_secs(3600))
            .unwrap();
    }
    assert_eq!(query_hit_and_accessed(&cache, "k_flush").0, 11);
    drop(cache);

    let reopened = RemoteCache::open(db_path, images_dir, DEFAULT_MAX_CACHE_BYTES).unwrap();
    let (hits_persisted, _) = query_hit_and_accessed(&reopened, "k_flush");
    assert_eq!(hits_persisted, 15);
}

#[tokio::test]
async fn image_cache_revalidates_with_304_without_overwriting_local_file() {
    let tmp = TempDirGuard::new("stage3_image_304");
    let db_path = tmp.path().join("remote_cache.db");
    let images_dir = tmp.path().join("images");
    let remote = Arc::new(RemoteCache::open(db_path, images_dir, DEFAULT_MAX_CACHE_BYTES).unwrap());

    let server = MockServer::start().await;
    let png_bytes = make_png_bytes(64, 64);

    // 首次请求返回 200 OK 并附带 ETag
    Mock::given(method("GET"))
        .and(path("/icon-304.png"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("etag", "\"icon-v1\"")
                .set_body_bytes(png_bytes),
        )
        .expect(1)
        .mount(&server)
        .await;

    let image_cache = ImageCache::new(
        Arc::clone(&remote),
        reqwest::Client::new(),
        ImageCache::default_url_resolver(),
    )
    .with_soft_ttl(Duration::from_secs(60));

    let url = format!("{}/icon-304.png", server.uri());
    let (first_cached, first_bytes) = image_cache
        .fetch_and_cache_with_bytes(&url, CancellationToken::new())
        .await
        .unwrap();
    assert!(!first_cached.stale);
    assert!(first_cached.path.is_file());

    let disk_bytes_before = fs::read(&first_cached.path).unwrap();
    assert_eq!(disk_bytes_before, first_bytes);
    let mtime_before = fs::metadata(&first_cached.path)
        .unwrap()
        .modified()
        .unwrap();

    // 将该图片记录设为过期（超过 60s soft_ttl）
    let hash = url_hash(&url);
    let expired_at = unix_timestamp_secs() - 3_600;
    remote
        .set_image_timestamps(&hash, expired_at, expired_at)
        .unwrap();

    let stale_lookup = image_cache.get_cached_image(&url).unwrap();
    assert!(stale_lookup.is_stale());

    // 稍作等待，确保若发生磁盘覆写其 mtime 必然发生变化
    tokio::time::sleep(Duration::from_millis(50)).await;

    // 刷新请求必须携带 If-None-Match: "icon-v1"，服务端返回 304 Not Modified 与新 ETag
    server.reset().await;
    Mock::given(method("GET"))
        .and(path("/icon-304.png"))
        .and(header("if-none-match", "\"icon-v1\""))
        .respond_with(ResponseTemplate::new(304).insert_header("etag", "\"icon-v2\""))
        .expect(1)
        .mount(&server)
        .await;

    let (revalidated, revalidated_bytes) = image_cache
        .fetch_and_cache_with_bytes(&url, CancellationToken::new())
        .await
        .unwrap();
    assert!(!revalidated.stale);
    assert_eq!(revalidated.path, first_cached.path);
    assert_eq!(revalidated_bytes, disk_bytes_before);

    // 验证本地磁盘文件内容与 mtime 均未被覆写
    let disk_bytes_after = fs::read(&first_cached.path).unwrap();
    let mtime_after = fs::metadata(&first_cached.path)
        .unwrap()
        .modified()
        .unwrap();
    assert_eq!(disk_bytes_after, disk_bytes_before);
    assert_eq!(mtime_after, mtime_before);

    // 验证缓存已恢复 Fresh，且数据库中 ETag 已更新为 "icon-v2"
    let fresh_lookup = image_cache.get_cached_image(&url).unwrap();
    assert!(fresh_lookup.is_fresh());
    assert!(!fresh_lookup.into_value().unwrap().stale);
    let db_record = remote.get_image_record(&hash).unwrap().unwrap();
    assert_eq!(db_record.etag.as_deref(), Some("\"icon-v2\""));
    assert!(db_record.fetched_at > expired_at);
}

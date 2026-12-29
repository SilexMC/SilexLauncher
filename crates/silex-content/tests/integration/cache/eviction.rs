//! 远程缓存治理测试：策略表与配额常量、2 MiB 准入控制、分类隔离滞后淘汰、
//! 价值感知排序与 Pinning 保活、SQLite PRAGMA 升级与自适应空间回收。

use std::fs;
use std::path::Path;
use std::time::Duration;

use rusqlite::{Connection, params};
use silex_content::cache::{
    ANIMATED_ICON_MAX_FRAMES, CATEGORY_HASH_MISS, CATEGORY_LOADER_LIST, CATEGORY_PROJECT,
    CATEGORY_SEARCH, CATEGORY_VERSIONS, DEFAULT_MAX_CACHE_BYTES, DEFAULT_MAX_IMAGE_CACHE_BYTES,
    DEFAULT_MAX_METADATA_CACHE_BYTES, EvictionPriority, HARD_TTL_DEFAULT, HARD_TTL_HASH_MISS,
    HARD_TTL_LOADER_LIST, HARD_TTL_PROJECT, HARD_TTL_SEARCH, HARD_TTL_VERSIONS, ImageCacheRecord,
    MAX_ANIMATED_DECODED_BYTES, MAX_SINGLE_METADATA_ENTRY_BYTES, MAX_VERSIONS_ENTRIES,
    MetadataWriteItem, RemoteCache, policy_for_category,
};
use silex_content::test_support::{
    lock_read_conn, lock_write_conn, unix_timestamp_secs, upsert_image_record,
};

use crate::integration::common::{TempDirGuard, make_incompressible_utf8, set_metadata_timestamps};

fn actual_db_disk_bytes(db_path: &Path) -> u64 {
    let mut total = fs::metadata(db_path).map(|m| m.len()).unwrap_or(0);
    for suffix in ["-wal", "-shm"] {
        let mut os = db_path.as_os_str().to_os_string();
        os.push(suffix);
        total = total.saturating_add(fs::metadata(Path::new(&os)).map(|m| m.len()).unwrap_or(0));
    }
    total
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
fn sqlite_pragmas_upgrade_legacy_db_to_incremental_auto_vacuum_and_shrink_on_clear() {
    let tmp = TempDirGuard::new("sqlite_pragma");
    let db_path = tmp.path().join("remote_cache.db");
    let images_dir = tmp.path().join("images");

    {
        let conn = Connection::open(&db_path).unwrap();
        conn.execute_batch("PRAGMA auto_vacuum = NONE; CREATE TABLE legacy_dummy(id INTEGER);")
            .unwrap();
        let av: i64 = conn
            .query_row("PRAGMA auto_vacuum", [], |row| row.get(0))
            .unwrap();
        assert_eq!(av, 0);
    }

    let cache = RemoteCache::open(db_path.clone(), images_dir, DEFAULT_MAX_CACHE_BYTES).unwrap();
    let payload = make_incompressible_utf8(32 * 1024, 0x9E37_79B9_7F4A_7C15);
    for i in 0..20 {
        cache
            .put_metadata(&format!("k_{i}"), "modrinth:project", &payload, None, None)
            .unwrap();
    }
    let wal_path = tmp.path().join("remote_cache.db-wal");
    let total_disk_bytes = |db: &Path, wal: &Path| -> u64 {
        fs::metadata(db).map(|m| m.len()).unwrap_or(0)
            + fs::metadata(wal).map(|m| m.len()).unwrap_or(0)
    };
    let size_before_clear = total_disk_bytes(&db_path, &wal_path);
    assert!(
        size_before_clear > 500 * 1024,
        "expected combined db+wal size > 500 KiB, got {size_before_clear}"
    );

    cache.clear_all().unwrap();
    let size_after_clear = total_disk_bytes(&db_path, &wal_path);
    assert!(
        size_after_clear < size_before_clear / 4,
        "expected db+wal to shrink after clear_all: before={size_before_clear}, after={size_after_clear}"
    );
    drop(cache);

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
fn category_policy_table_and_prune_expired_cover_loader_list_and_unknown() {
    let project = policy_for_category(CATEGORY_PROJECT);
    assert_eq!(
        (
            project.max_bytes,
            project.max_entries,
            project.hard_ttl,
            project.eviction_priority
        ),
        (
            8 * 1024 * 1024,
            2_500,
            HARD_TTL_PROJECT,
            EvictionPriority::Low
        )
    );

    let loader = policy_for_category(CATEGORY_LOADER_LIST);
    assert_eq!(
        (
            loader.max_bytes,
            loader.max_entries,
            loader.hard_ttl,
            loader.eviction_priority
        ),
        (
            2 * 1024 * 1024,
            300,
            HARD_TTL_LOADER_LIST,
            EvictionPriority::Low
        )
    );

    let versions = policy_for_category(CATEGORY_VERSIONS);
    assert_eq!(
        (
            versions.max_bytes,
            versions.max_entries,
            versions.hard_ttl,
            versions.eviction_priority
        ),
        (
            14 * 1024 * 1024,
            200,
            HARD_TTL_VERSIONS,
            EvictionPriority::Medium
        )
    );
    assert_eq!(versions.max_entries, MAX_VERSIONS_ENTRIES);

    let search = policy_for_category(CATEGORY_SEARCH);
    assert_eq!(
        (
            search.max_bytes,
            search.max_entries,
            search.hard_ttl,
            search.eviction_priority
        ),
        (
            6 * 1024 * 1024,
            300,
            HARD_TTL_SEARCH,
            EvictionPriority::High
        )
    );

    let hash_miss = policy_for_category(CATEGORY_HASH_MISS);
    assert_eq!(
        (
            hash_miss.max_bytes,
            hash_miss.max_entries,
            hash_miss.hard_ttl,
            hash_miss.eviction_priority
        ),
        (
            1024 * 1024,
            2_000,
            HARD_TTL_HASH_MISS,
            EvictionPriority::High
        )
    );

    let fallback = policy_for_category("custom:unknown");
    assert_eq!(
        (
            fallback.max_bytes,
            fallback.max_entries,
            fallback.hard_ttl,
            fallback.eviction_priority
        ),
        (1024 * 1024, 200, HARD_TTL_DEFAULT, EvictionPriority::Medium)
    );

    let tmp = TempDirGuard::new("prune_loader_unknown");
    let cache =
        RemoteCache::open_in_memory(tmp.path().join("images"), DEFAULT_MAX_CACHE_BYTES).unwrap();
    let now = unix_timestamp_secs();

    for (k, cat, val, age) in [
        ("loader:fabric:old", CATEGORY_LOADER_LIST, "[]", 15 * 86_400),
        (
            "loader:fabric:fresh",
            CATEGORY_LOADER_LIST,
            "[]",
            5 * 86_400,
        ),
        ("custom:old", "custom:unknown", "{}", 15 * 86_400),
        ("custom:fresh", "custom:unknown", "{}", 3 * 86_400),
    ] {
        cache.put_metadata(k, cat, val, None, None).unwrap();
        set_metadata_timestamps(&cache, k, now - age, now - age);
    }

    assert_eq!(cache.prune_expired_metadata().unwrap(), 2);
    assert_eq!(cache.stats().unwrap().metadata_count, 2);
    assert!(
        cache
            .get_metadata("loader:fabric:old", Duration::from_secs(60))
            .unwrap()
            .is_miss()
    );
    assert!(
        cache
            .get_metadata("custom:old", Duration::from_secs(60))
            .unwrap()
            .is_miss()
    );
    assert!(
        cache
            .get_metadata("loader:fabric:fresh", Duration::from_secs(60))
            .unwrap()
            .value()
            .is_some()
    );
    assert!(
        cache
            .get_metadata("custom:fresh", Duration::from_secs(60))
            .unwrap()
            .value()
            .is_some()
    );
}

#[test]
fn admission_policy_rejects_oversized_entry_and_deletes_stale_key() {
    let tmp = TempDirGuard::new("admission_2mib");
    let cache =
        RemoteCache::open_in_memory(tmp.path().join("images"), DEFAULT_MAX_CACHE_BYTES).unwrap();

    cache
        .put_metadata("k_big", CATEGORY_VERSIONS, r#"{"old":true}"#, None, None)
        .unwrap();
    assert_eq!(cache.stats().unwrap().metadata_count, 1);

    let oversized = make_incompressible_utf8(
        (MAX_SINGLE_METADATA_ENTRY_BYTES as usize) + 64 * 1024,
        0x1234_5678_9ABC_DEF0,
    );
    cache
        .put_metadata("k_big", CATEGORY_VERSIONS, &oversized, None, None)
        .unwrap();

    assert!(
        cache
            .get_metadata("k_big", Duration::from_secs(600))
            .unwrap()
            .is_miss()
    );
    assert_eq!(cache.stats().unwrap().metadata_count, 0);
    assert_eq!(cache.stats().unwrap().metadata_bytes, 0);

    cache
        .put_metadata_batch(&[
            MetadataWriteItem {
                key: "k_ok",
                category: CATEGORY_PROJECT,
                payload: r#"{"ok":true}"#,
                etag: None,
                last_modified: None,
            },
            MetadataWriteItem {
                key: "k_big2",
                category: CATEGORY_VERSIONS,
                payload: &oversized,
                etag: None,
                last_modified: None,
            },
        ])
        .unwrap();
    assert_eq!(cache.stats().unwrap().metadata_count, 1);
    assert!(
        cache
            .get_metadata("k_ok", Duration::from_secs(600))
            .unwrap()
            .is_fresh()
    );
    assert!(
        cache
            .get_metadata("k_big2", Duration::from_secs(600))
            .unwrap()
            .is_miss()
    );
}

#[test]
fn category_isolation_hysteresis_evicts_only_oversized_category_to_85_percent() {
    let tmp = TempDirGuard::new("isolation_hysteresis");
    let cache =
        RemoteCache::open_in_memory(tmp.path().join("images"), DEFAULT_MAX_CACHE_BYTES).unwrap();

    for i in 0..5 {
        cache
            .put_metadata(
                &format!("{CATEGORY_PROJECT}:p{i}"),
                CATEGORY_PROJECT,
                r#"{"id":"p"}"#,
                None,
                None,
            )
            .unwrap();
        cache
            .put_metadata(
                &format!("{CATEGORY_LOADER_LIST}:l{i}"),
                CATEGORY_LOADER_LIST,
                r#"["1.21"]"#,
                None,
                None,
            )
            .unwrap();
    }

    let now = unix_timestamp_secs();
    for i in 0..MAX_VERSIONS_ENTRIES {
        let key = format!("{CATEGORY_VERSIONS}:v{i:03}");
        cache
            .put_metadata(&key, CATEGORY_VERSIONS, "[]", None, None)
            .unwrap();
        set_metadata_timestamps(&cache, &key, now - 1_000 + i as i64, now - 1_000 + i as i64);
    }
    assert_eq!(
        cache.stats().unwrap().metadata_count,
        (MAX_VERSIONS_ENTRIES + 10) as u64
    );

    cache
        .put_metadata(
            &format!("{CATEGORY_VERSIONS}:v_trigger"),
            CATEGORY_VERSIONS,
            "[]",
            None,
            None,
        )
        .unwrap();

    let expected_versions_low = (MAX_VERSIONS_ENTRIES as u64 * 85) / 100;
    assert_eq!(
        cache.stats().unwrap().metadata_count,
        expected_versions_low + 10
    );

    for i in 0..5 {
        assert!(
            cache
                .get_metadata(
                    &format!("{CATEGORY_PROJECT}:p{i}"),
                    Duration::from_secs(600)
                )
                .unwrap()
                .is_fresh()
        );
        assert!(
            cache
                .get_metadata(
                    &format!("{CATEGORY_LOADER_LIST}:l{i}"),
                    Duration::from_secs(600)
                )
                .unwrap()
                .is_fresh()
        );
    }

    let chunk = make_incompressible_utf8(200 * 1024, 0xCAFE_BABE_0000_0001);
    for i in 0..6 {
        let key = format!("unknown:blob:{i}");
        cache
            .put_metadata(&key, "custom:blob", &chunk, None, None)
            .unwrap();
        set_metadata_timestamps(&cache, &key, now - 100 + i as i64, now - 100 + i as i64);
    }
    let unknown_bytes: i64 = {
        let conn = lock_read_conn(&cache).unwrap();
        conn.query_row(
            "SELECT COALESCE(SUM(size_bytes), 0) FROM metadata_cache WHERE category = 'custom:blob'",
            [],
            |row| row.get(0),
        )
        .unwrap()
    };
    let fallback_low = (policy_for_category("custom:blob").max_bytes * 85) / 100;
    assert!(
        (unknown_bytes as u64) <= fallback_low,
        "expected unknown category <= {fallback_low}, got {unknown_bytes}"
    );
    for i in 0..5 {
        assert!(
            cache
                .get_metadata(
                    &format!("{CATEGORY_PROJECT}:p{i}"),
                    Duration::from_secs(600)
                )
                .unwrap()
                .is_fresh()
        );
    }
}

#[test]
fn value_aware_eviction_and_pinning_protect_hot_small_and_pinned_entries() {
    let tmp = TempDirGuard::new("value_pinning");
    let cache = RemoteCache::open_in_memory(tmp.path().join("images"), 128 * 1024)
        .unwrap()
        .with_category_budgets(90 * 1024, 38 * 1024);

    let big_cold = make_incompressible_utf8(40 * 1024, 0xAAAA_0001);
    let big_pinned = make_incompressible_utf8(40 * 1024, 0xBBBB_0002);
    let small_hot = make_incompressible_utf8(2 * 1024, 0xCCCC_0003);
    let trigger_entry = make_incompressible_utf8(20 * 1024, 0xDDDD_0004);

    let key_cold = format!("{CATEGORY_PROJECT}:cold_big");
    let key_pinned = format!("{CATEGORY_PROJECT}:installed_big");
    let key_hot = format!("{CATEGORY_PROJECT}:hot_small");
    let key_trigger = format!("{CATEGORY_PROJECT}:trigger");

    cache
        .put_metadata(&key_cold, CATEGORY_PROJECT, &big_cold, None, None)
        .unwrap();
    cache
        .put_metadata(&key_pinned, CATEGORY_PROJECT, &big_pinned, None, None)
        .unwrap();
    cache
        .put_metadata(&key_hot, CATEGORY_PROJECT, &small_hot, None, None)
        .unwrap();

    assert_eq!(
        cache
            .sync_pinned_projects(&["installed_big".to_owned(), "non_existent".to_owned()])
            .unwrap(),
        1
    );
    for _ in 0..5 {
        assert!(
            cache
                .get_metadata(&key_hot, Duration::from_secs(600))
                .unwrap()
                .is_fresh()
        );
    }

    let now = unix_timestamp_secs();
    for key in [&key_cold, &key_pinned, &key_hot] {
        set_metadata_timestamps(&cache, key, now - 60, now - 60);
    }

    cache
        .put_metadata(&key_trigger, CATEGORY_PROJECT, &trigger_entry, None, None)
        .unwrap();

    assert!(
        cache
            .get_metadata(&key_cold, Duration::from_secs(600))
            .unwrap()
            .is_miss()
    );
    assert!(
        cache
            .get_metadata(&key_pinned, Duration::from_secs(600))
            .unwrap()
            .is_fresh()
    );
    assert!(
        cache
            .get_metadata(&key_hot, Duration::from_secs(600))
            .unwrap()
            .is_fresh()
    );
    assert_eq!(cache.sync_pinned_projects(&[]).unwrap(), 0);
}

#[test]
fn compact_storage_reclaims_space_on_high_hole_ratio() {
    let tmp = TempDirGuard::new("compact_storage");
    let db_path = tmp.path().join("remote_cache.db");
    let images_dir = tmp.path().join("images");

    let cache = RemoteCache::open(db_path.clone(), images_dir, DEFAULT_MAX_CACHE_BYTES).unwrap();
    let blob = make_incompressible_utf8(32 * 1024, 0x9E37_79B9_7F4A_7C15);
    for i in 0..24 {
        cache
            .put_metadata(
                &format!("{CATEGORY_PROJECT}:blob_{i}"),
                CATEGORY_PROJECT,
                &blob,
                None,
                None,
            )
            .unwrap();
    }

    assert!(!cache.compact_storage().unwrap());
    {
        let conn = lock_write_conn(&cache).unwrap();
        conn.execute(
            "DELETE FROM metadata_cache WHERE cache_key != ?1",
            params![format!("{CATEGORY_PROJECT}:blob_0")],
        )
        .unwrap();
    }

    let before_bytes = actual_db_disk_bytes(&db_path);
    assert!(cache.compact_storage().unwrap());
    let after_bytes = actual_db_disk_bytes(&db_path);
    let free_after: i64 = {
        let conn = lock_read_conn(&cache).unwrap();
        conn.query_row("PRAGMA freelist_count", [], |r| r.get(0))
            .unwrap()
    };
    assert_eq!(free_after, 0);
    assert!(
        after_bytes < before_bytes / 2,
        "expected compact_storage to reclaim disk space: before={before_bytes}, after={after_bytes}"
    );
    assert!(!cache.compact_storage().unwrap());
}

#[test]
fn honest_cache_stats_reports_raw_bytes_and_disk_bytes() {
    let tmp = TempDirGuard::new("honest_stats");
    let db_path = tmp.path().join("remote_cache.db");
    let images_dir = tmp.path().join("images");

    let cache = RemoteCache::open(db_path.clone(), images_dir, DEFAULT_MAX_CACHE_BYTES).unwrap();
    let compressible = format!(r#"{{"items":[{}]}}"#, r#"{"name":"sodium"},"#.repeat(400));
    cache
        .put_metadata(
            &format!("{CATEGORY_VERSIONS}:sodium"),
            CATEGORY_VERSIONS,
            &compressible,
            None,
            None,
        )
        .unwrap();

    let now = unix_timestamp_secs();
    upsert_image_record(
        &cache,
        &ImageCacheRecord {
            url_hash: "img_hash_01".to_owned(),
            source_url: "https://example.test/icon.webp".to_owned(),
            rel_path: "im/img_hash_01.webp".to_owned(),
            width: 128,
            height: 128,
            size_bytes: 4096,
            etag: None,
            fetched_at: now,
            last_accessed_at: now,
            light_backdrop: Some(false),
        },
    )
    .unwrap();

    let stats = cache.stats().unwrap();
    assert_eq!(stats.metadata_count, 1);
    assert_eq!(stats.metadata_raw_bytes, compressible.len() as u64);
    assert!(stats.metadata_bytes < stats.metadata_raw_bytes);
    assert_eq!(stats.image_count, 1);
    assert_eq!(stats.image_bytes, 4096);
    assert_eq!(stats.total_bytes, stats.metadata_bytes + stats.image_bytes);

    let expected_db_disk = actual_db_disk_bytes(&db_path);
    assert!(stats.db_disk_bytes > 0);
    assert_eq!(stats.db_disk_bytes, expected_db_disk);
    assert_eq!(
        stats.total_disk_bytes,
        stats.db_disk_bytes + stats.image_bytes
    );
}

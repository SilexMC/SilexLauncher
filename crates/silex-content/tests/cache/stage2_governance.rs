//! Stage 2 远程缓存治理测试：分类策略与硬 TTL、2 MiB 准入控制、分类隔离 100%/85% 滞后淘汰、
//! 价值感知排序与 Pinning 保活、自适应物理空间回收与诚实统计。

use std::fs;
use std::path::Path;
use std::time::Duration;

use rusqlite::params;

use super::*;
use crate::cache::schema::unix_timestamp_secs;

fn make_incompressible_utf8(min_bytes: usize, seed: u64) -> String {
    let mut state = seed;
    let mut next_u32 = || -> u32 {
        state = state
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (state >> 32) as u32
    };
    let mut out = String::with_capacity(min_bytes + 4);
    while out.len() < min_bytes {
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
fn category_policy_table_and_prune_expired_cover_loader_list_and_unknown() {
    let project = policy_for_category(CATEGORY_PROJECT);
    assert_eq!(project.max_bytes, 8 * 1024 * 1024);
    assert_eq!(project.max_entries, 2_500);
    assert_eq!(project.hard_ttl, HARD_TTL_PROJECT);
    assert_eq!(project.eviction_priority, EvictionPriority::Low);

    let loader = policy_for_category(CATEGORY_LOADER_LIST);
    assert_eq!(loader.max_bytes, 2 * 1024 * 1024);
    assert_eq!(loader.max_entries, 300);
    assert_eq!(loader.hard_ttl, HARD_TTL_LOADER_LIST);
    assert_eq!(loader.eviction_priority, EvictionPriority::Low);

    let versions = policy_for_category(CATEGORY_VERSIONS);
    assert_eq!(versions.max_bytes, 14 * 1024 * 1024);
    assert_eq!(versions.max_entries, 200);
    assert_eq!(versions.max_entries, MAX_VERSIONS_ENTRIES);
    assert_eq!(versions.hard_ttl, HARD_TTL_VERSIONS);
    assert_eq!(versions.eviction_priority, EvictionPriority::Medium);

    let search = policy_for_category(CATEGORY_SEARCH);
    assert_eq!(search.max_bytes, 6 * 1024 * 1024);
    assert_eq!(search.max_entries, 300);
    assert_eq!(search.hard_ttl, HARD_TTL_SEARCH);
    assert_eq!(search.eviction_priority, EvictionPriority::High);

    let hash_miss = policy_for_category(CATEGORY_HASH_MISS);
    assert_eq!(hash_miss.max_bytes, 1024 * 1024);
    assert_eq!(hash_miss.max_entries, 2_000);
    assert_eq!(hash_miss.hard_ttl, HARD_TTL_HASH_MISS);
    assert_eq!(hash_miss.eviction_priority, EvictionPriority::High);

    let fallback = policy_for_category("custom:unknown");
    assert_eq!(fallback.max_bytes, 1024 * 1024);
    assert_eq!(fallback.max_entries, 200);
    assert_eq!(fallback.hard_ttl, HARD_TTL_DEFAULT);
    assert_eq!(fallback.eviction_priority, EvictionPriority::Medium);

    // 验证 prune_expired_metadata 覆盖 loader:list 与兜底未知分类（硬 TTL 均为 14 天）
    let tmp = TempDirGuard::new("prune_loader_unknown");
    let cache =
        RemoteCache::open_in_memory(tmp.path().join("images"), DEFAULT_MAX_CACHE_BYTES).unwrap();
    let now = unix_timestamp_secs();

    cache
        .put_metadata("loader:fabric:old", CATEGORY_LOADER_LIST, "[]", None, None)
        .unwrap();
    cache
        .put_metadata(
            "loader:fabric:fresh",
            CATEGORY_LOADER_LIST,
            "[]",
            None,
            None,
        )
        .unwrap();
    cache
        .put_metadata("custom:old", "custom:unknown", "{}", None, None)
        .unwrap();
    cache
        .put_metadata("custom:fresh", "custom:unknown", "{}", None, None)
        .unwrap();

    cache
        .set_metadata_timestamps("loader:fabric:old", now - 15 * 86_400, now - 15 * 86_400)
        .unwrap();
    cache
        .set_metadata_timestamps("loader:fabric:fresh", now - 5 * 86_400, now - 5 * 86_400)
        .unwrap();
    cache
        .set_metadata_timestamps("custom:old", now - 15 * 86_400, now - 15 * 86_400)
        .unwrap();
    cache
        .set_metadata_timestamps("custom:fresh", now - 3 * 86_400, now - 3 * 86_400)
        .unwrap();

    let pruned = cache.prune_expired_metadata().unwrap();
    assert_eq!(pruned, 2);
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

    // 先写入同键合规旧值
    cache
        .put_metadata("k_big", CATEGORY_VERSIONS, r#"{"old":true}"#, None, None)
        .unwrap();
    assert_eq!(cache.stats().unwrap().metadata_count, 1);

    // 构造压缩后仍 > 2 MiB 的高熵不可压缩载荷
    let oversized = make_incompressible_utf8(
        (MAX_SINGLE_METADATA_ENTRY_BYTES as usize) + 64 * 1024,
        0x1234_5678_9ABC_DEF0,
    );
    cache
        .put_metadata("k_big", CATEGORY_VERSIONS, &oversized, None, None)
        .unwrap();

    // 应跳过入库并删除旧值
    assert!(
        cache
            .get_metadata("k_big", Duration::from_secs(600))
            .unwrap()
            .is_miss()
    );
    assert_eq!(cache.stats().unwrap().metadata_count, 0);
    assert_eq!(cache.stats().unwrap().metadata_bytes, 0);

    // 批量写入混合正常条目与超限条目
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

    // 写入受保护分类：modrinth:project 与 loader:list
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

    // 写入恰好 200 条 modrinth:versions（达到 100% 但未超限），不应触发淘汰
    let now = unix_timestamp_secs();
    for i in 0..MAX_VERSIONS_ENTRIES {
        let key = format!("{CATEGORY_VERSIONS}:v{i:03}");
        cache
            .put_metadata(&key, CATEGORY_VERSIONS, "[]", None, None)
            .unwrap();
        cache
            .set_metadata_timestamps(&key, now - 1_000 + i as i64, now - 1_000 + i as i64)
            .unwrap();
    }
    assert_eq!(
        cache.stats().unwrap().metadata_count,
        (MAX_VERSIONS_ENTRIES + 10) as u64
    );

    // 写入第 201 条触发 100% 高水位 -> 仅在 modrinth:versions 内收口至 <= 85%（170 条）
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

    // 验证 modrinth:project 与 loader:list 零误杀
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

    // 再测试字节上限隔离：兜底未知分类（上限 1 MiB）超限，只淘汰自身至 <= 85%
    let chunk = make_incompressible_utf8(200 * 1024, 0xCAFE_BABE_0000_0001);
    for i in 0..6 {
        let key = format!("unknown:blob:{i}");
        cache
            .put_metadata(&key, "custom:blob", &chunk, None, None)
            .unwrap();
        cache
            .set_metadata_timestamps(&key, now - 100 + i as i64, now - 100 + i as i64)
            .unwrap();
    }
    let unknown_bytes: i64 = {
        let conn = cache.lock_read_conn().unwrap();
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
    // project 分类仍然完好无损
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
    // 元数据上限设为 90 KiB，低水位约 76.5 KiB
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

    // 固定已安装项目 installed_big
    let pinned_count = cache
        .sync_pinned_projects(&["installed_big".to_owned(), "non_existent".to_owned()])
        .unwrap();
    assert_eq!(pinned_count, 1);

    // 多次访问 hot_small 提高其 hit_count
    for _ in 0..5 {
        assert!(
            cache
                .get_metadata(&key_hot, Duration::from_secs(600))
                .unwrap()
                .is_fresh()
        );
    }

    // 对齐三条时间戳，消除时间差，纯粹验证价值分 + pinning 排序
    let now = unix_timestamp_secs();
    for key in [&key_cold, &key_pinned, &key_hot] {
        cache
            .set_metadata_timestamps(key, now - 60, now - 60)
            .unwrap();
    }

    // 写入 trigger_entry，总占用 40 + 40 + 2 + 20 = 102 KiB > 90 KiB，触发淘汰至 <= 76.5 KiB
    cache
        .put_metadata(&key_trigger, CATEGORY_PROJECT, &trigger_entry, None, None)
        .unwrap();

    // 大而冷且未 pinned 的 cold_big 应最先被淘汰；pinned 与小而热均保留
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

    // 同步空列表应清除所有 pin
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

    // 无空洞时 compact_storage 不应触发
    assert!(!cache.compact_storage().unwrap());

    // 在测试中直接删除大部分行制造 >= 25% 空洞率（跳过运行期自动 incremental_vacuum）
    {
        let conn = cache.lock_write_conn().unwrap();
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
        let conn = cache.lock_read_conn().unwrap();
        conn.query_row("PRAGMA freelist_count", [], |r| r.get(0))
            .unwrap()
    };
    assert_eq!(free_after, 0);
    assert!(
        after_bytes < before_bytes / 2,
        "expected compact_storage to reclaim disk space: before={before_bytes}, after={after_bytes}"
    );

    // 回收完毕后再次调用应返回 false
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
    cache
        .upsert_image_record(&ImageCacheRecord {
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
        })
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

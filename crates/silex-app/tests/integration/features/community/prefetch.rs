//! Modrinth 批量预热、单飞注册表与悬停内存热槽集成测试。

use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use silex_app::test_support::features::community::{
    BATCH_PREFETCH_LIMIT, CachedSlot, CommunityL1Cache, HoverHotBundle, PROJECT_CACHE_CATEGORY,
    PROJECT_SOFT_TTL, PrefetchBundleOutcome, PrefetchRegistry, ProjectBundleRequest,
    SingleflightSlot, VERSIONS_SOFT_TTL, cache_get_json_stale_fallback, cache_get_json_with_meta,
    cache_peek_metadata, cache_put_json, cache_put_project_bundle, cache_put_projects_batch,
    fetch_project_bundle, filter_batch_prefetch_ids_with_ttl, project_cache_key,
    versions_cache_key, wait_for_prefetch,
};
use silex_content::cache::{CacheLookup, DEFAULT_MAX_CACHE_BYTES, RemoteCache};
use silex_content::modrinth::{CacheValidators, ProjectDetail, ProjectVersion, SearchResult};
use silex_core::net::{MirrorProvider, ResourceKind};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

struct LocalMockMirror {
    base_url: String,
}

impl MirrorProvider for LocalMockMirror {
    fn resolve_candidates(
        &self,
        _kind: ResourceKind,
        official_url: &str,
    ) -> silex_core::Result<Vec<String>> {
        let rewritten = official_url.replace("https://api.modrinth.com", &self.base_url);
        Ok(vec![rewritten])
    }
}

async fn spawn_hover_mock_server() -> std::io::Result<String> {
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let addr = listener.local_addr()?;
    let base_url = format!("http://{addr}");

    tokio::spawn(async move {
        for _ in 0..4 {
            let Ok((mut stream, _)) = listener.accept().await else {
                break;
            };
            tokio::spawn(async move {
                let mut buf = [0u8; 4096];
                let Ok(n) = stream.read(&mut buf).await else {
                    return;
                };
                let req = String::from_utf8_lossy(&buf[..n]);
                let first_line = req.lines().next().unwrap_or("");
                let (etag, body) = if first_line.contains("/version") {
                    (
                        "\"vers-etag-1\"",
                        r#"[{"id":"ver-1","project_id":"sodium","name":"0.6.0","version_number":"0.6.0","changelog":"huge changelog text","version_type":"release","loaders":["fabric"],"game_versions":["1.21.1"],"featured":true,"downloads":100,"files":[],"dependencies":[]}]"#,
                    )
                } else {
                    (
                        "\"proj-etag-1\"",
                        r#"{"id":"sodium","slug":"sodium","title":"Sodium","description":"Fast renderer"}"#,
                    )
                };
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nETag: {etag}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = stream.write_all(resp.as_bytes()).await;
                let _ = stream.shutdown().await;
            });
        }
    });

    Ok(base_url)
}

struct TempDirGuard(PathBuf);

impl TempDirGuard {
    fn new(prefix: &str) -> std::io::Result<Self> {
        let dir = std::env::temp_dir().join(format!("silex_prefetch_{prefix}_{}", Uuid::new_v4()));
        fs::create_dir_all(&dir)?;
        Ok(Self(dir))
    }
}

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn sample_project(id: &str, title: &str) -> ProjectDetail {
    ProjectDetail {
        id: id.to_owned(),
        slug: id.to_owned(),
        title: title.to_owned(),
        ..ProjectDetail::default()
    }
}

#[test]
fn filter_batch_prefetch_ids_skips_fresh_and_keeps_miss_and_stale()
-> Result<(), Box<dyn std::error::Error>> {
    let tmp = TempDirGuard::new("batch_filter")?;
    let cache = Arc::new(RemoteCache::open_in_memory(
        tmp.0.join("images"),
        DEFAULT_MAX_CACHE_BYTES,
    )?);
    let remote_cache = Some(cache);

    let cached_a = sample_project("proj-fresh", "Fresh Mod");
    cache_put_json(
        &remote_cache,
        &project_cache_key("proj-fresh"),
        PROJECT_CACHE_CATEGORY,
        &cached_a,
    );

    let input = vec![
        "proj-fresh".to_owned(),
        "proj-miss-1".to_owned(),
        "  ".to_owned(),
        "proj-miss-1".to_owned(),
        "proj-miss-2".to_owned(),
    ];

    // 1. Fresh 条目被跳过，Miss 条目被保留且去重、忽略空白
    let filtered_fresh =
        filter_batch_prefetch_ids_with_ttl(&remote_cache, &input, 20, PROJECT_SOFT_TTL);
    assert_eq!(
        filtered_fresh,
        vec!["proj-miss-1".to_owned(), "proj-miss-2".to_owned()]
    );

    // 2. 当 TTL 过期（Duration::ZERO 判定为 Stale）时，已缓存的 Stale 条目也会被保留
    let filtered_stale =
        filter_batch_prefetch_ids_with_ttl(&remote_cache, &input, 20, Duration::ZERO);
    assert_eq!(
        filtered_stale,
        vec![
            "proj-fresh".to_owned(),
            "proj-miss-1".to_owned(),
            "proj-miss-2".to_owned(),
        ]
    );

    // 3. 超过 limit（20 条）时截断
    let many: Vec<String> = (0..25).map(|i| format!("proj-{i}")).collect();
    let capped = filter_batch_prefetch_ids_with_ttl(
        &remote_cache,
        &many,
        BATCH_PREFETCH_LIMIT,
        PROJECT_SOFT_TTL,
    );
    assert_eq!(capped.len(), BATCH_PREFETCH_LIMIT);
    assert_eq!(capped.first().map(String::as_str), Some("proj-0"));
    assert_eq!(capped.last().map(String::as_str), Some("proj-19"));

    Ok(())
}

#[tokio::test]
async fn in_flight_prefetch_dedup_notifies_subscriber_and_respects_cancellation() {
    let registry = Arc::new(PrefetchRegistry::new());

    // 1. 首次登记成功，重复登记同一 project_id 被去重跳过
    let guard = registry.register_hover_prefetch("sodium");
    assert!(guard.is_some());
    assert!(registry.register_hover_prefetch("sodium").is_none());

    // 2. 订阅者等待同一份在途预取，完成后直接拿到 Ready 结果
    let rx = registry.subscribe("sodium");
    assert!(rx.is_some());
    if let (Some(guard), Some(rx)) = (guard, rx) {
        let waiter_cancel = CancellationToken::new();
        let waiter = tokio::spawn(async move { wait_for_prefetch(rx, &waiter_cancel).await });

        guard.complete(PrefetchBundleOutcome::Ready {
            detail: Box::new(sample_project("sodium", "Sodium")),
            versions: Vec::new(),
            any_changed: true,
        });

        let outcome = waiter.await;
        assert!(matches!(
            outcome,
            Ok(Some(PrefetchBundleOutcome::Ready {
                ref detail,
                any_changed: true,
                ..
            })) if detail.id == "sodium" && detail.title == "Sodium"
        ));
    }

    // 完成后注册表已清理，可再次登记
    assert!(registry.subscribe("sodium").is_none());

    // 3. 外部 CancellationToken 取消时，订阅者立即退出等待并返回 None
    let guard_cancel = registry.register_hover_prefetch("iris");
    let rx_cancel = registry.subscribe("iris");
    if let (Some(guard_cancel), Some(rx_cancel)) = (guard_cancel, rx_cancel) {
        let ext_cancel = CancellationToken::new();
        let ext_cancel_child = ext_cancel.clone();
        let waiter =
            tokio::spawn(async move { wait_for_prefetch(rx_cancel, &ext_cancel_child).await });

        ext_cancel.cancel();
        let cancelled_res = waiter.await;
        assert!(matches!(cancelled_res, Ok(None)));

        drop(guard_cancel);
    }

    // 4. 有界并发上限（2）优先淘汰最早的未认领任务，不会淘汰已被详情页认领的任务
    let g1 = registry.register_hover_prefetch("claimed-proj");
    let _claimed_rx = registry.subscribe("claimed-proj");
    let g2 = registry.register_hover_prefetch("unclaimed-proj");
    assert!(g1.is_some());
    assert!(g2.is_some());
    if let (Some(g1), Some(g2)) = (g1, g2) {
        let g1_token = g1.cancel_token();
        let g2_token = g2.cancel_token();
        let g3 = registry.register_hover_prefetch("newest-proj");
        assert!(g3.is_some());
        assert!(!g1_token.is_cancelled());
        assert!(g2_token.is_cancelled());
        drop(g1);
        drop(g2);
        drop(g3);
    }
}

#[test]
fn hover_hot_slot_is_bounded_lru_and_clears_on_route_leave() {
    let registry = PrefetchRegistry::new();
    for i in 0..10 {
        let id = format!("proj-{i}");
        registry.put_hover_hot_slot(
            &id,
            HoverHotBundle {
                detail: Arc::new(sample_project(&id, &id)),
                versions: Arc::new(Vec::new()),
                proj_validators: CacheValidators::default(),
                vers_validators: CacheValidators::default(),
            },
        );
    }
    // 容量上限为 8，最早的 proj-0 与 proj-1 已被淘汰
    assert!(!registry.has_hover_hot_slot("proj-0"));
    assert!(!registry.has_hover_hot_slot("proj-1"));
    assert!(registry.has_hover_hot_slot("proj-2"));
    assert!(registry.has_hover_hot_slot("proj-9"));

    // 消费取出后热槽移除
    let taken = registry.take_hover_hot_slot("proj-9");
    assert!(taken.is_some());
    assert!(!registry.has_hover_hot_slot("proj-9"));

    // 离页清理释放全部剩余热槽
    registry.clear_hover_hot_slots();
    assert!(!registry.has_hover_hot_slot("proj-2"));
}

#[tokio::test]
async fn singleflight_acquire_or_subscribe_deduplicates_concurrent_callers() {
    let registry = Arc::new(PrefetchRegistry::new());
    let first = registry.acquire_or_subscribe("lithium");
    let second = registry.acquire_or_subscribe("lithium");
    assert!(matches!(first, Some(SingleflightSlot::Leader(_))));
    assert!(matches!(second, Some(SingleflightSlot::Subscriber(_))));

    if let (Some(SingleflightSlot::Leader(guard)), Some(SingleflightSlot::Subscriber(rx))) =
        (first, second)
    {
        let cancel = CancellationToken::new();
        let waiter = tokio::spawn(async move { wait_for_prefetch(rx, &cancel).await });
        guard.complete(PrefetchBundleOutcome::Ready {
            detail: Box::new(sample_project("lithium", "Lithium")),
            versions: Vec::new(),
            any_changed: true,
        });
        let outcome = waiter.await;
        assert!(matches!(
            outcome,
            Ok(Some(PrefetchBundleOutcome::Ready { ref detail, .. })) if detail.id == "lithium"
        ));
    }
}

#[test]
fn community_l1_cache_enforces_bounds_and_ttl() {
    let l1 = CommunityL1Cache::with_capacities(2, 2);
    l1.put_project(
        "p1".to_owned(),
        Arc::new(sample_project("p1", "P1")),
        CacheValidators::default(),
    );
    l1.put_project(
        "p2".to_owned(),
        Arc::new(sample_project("p2", "P2")),
        CacheValidators::default(),
    );
    // 刷新 p1 热度后再插入 p3，应淘汰 p2
    assert!(l1.get_project("p1", PROJECT_SOFT_TTL).is_fresh());
    l1.put_project(
        "p3".to_owned(),
        Arc::new(sample_project("p3", "P3")),
        CacheValidators::default(),
    );
    assert!(l1.get_project("p1", PROJECT_SOFT_TTL).is_fresh());
    assert!(l1.get_project("p2", PROJECT_SOFT_TTL).is_miss());
    assert!(l1.get_project("p3", Duration::ZERO).is_stale());

    l1.put_search(
        "s1".to_owned(),
        Arc::new(SearchResult::default()),
        CacheValidators::default(),
    );
    assert!(matches!(
        l1.get_search("s1", Duration::from_secs(60)),
        CacheLookup::Fresh(_)
    ));

    l1.clear();
    assert!(l1.get_project("p1", PROJECT_SOFT_TTL).is_miss());
    assert!(l1.get_search("s1", Duration::from_secs(60)).is_miss());
}

#[test]
fn batch_put_and_bundle_put_strip_changelog_and_support_stale_fallback()
-> Result<(), Box<dyn std::error::Error>> {
    let tmp = TempDirGuard::new("bundle_strip")?;
    let cache = Arc::new(RemoteCache::open_in_memory(
        tmp.0.join("images"),
        DEFAULT_MAX_CACHE_BYTES,
    )?);
    let remote_cache = Some(cache);

    let batch = vec![
        sample_project("p-batch-1", "Batch 1"),
        sample_project("p-batch-2", "Batch 2"),
    ];
    cache_put_projects_batch(&remote_cache, &batch);
    assert!(
        cache_peek_metadata(
            &remote_cache,
            &project_cache_key("p-batch-1"),
            PROJECT_SOFT_TTL
        )
        .is_fresh()
    );
    assert!(
        cache_peek_metadata(
            &remote_cache,
            &project_cache_key("p-batch-2"),
            PROJECT_SOFT_TTL
        )
        .is_fresh()
    );

    let detail = sample_project("p-bundle", "Bundle Mod");
    let versions = vec![ProjectVersion {
        id: "v1".to_owned(),
        project_id: "p-bundle".to_owned(),
        changelog: Some("huge markdown changelog".to_owned()),
        ..ProjectVersion::default()
    }];
    cache_put_project_bundle(
        &remote_cache,
        "p-bundle",
        &detail,
        &CacheValidators::default(),
        &versions,
        &CacheValidators::default(),
    );

    let loaded_vers: Option<Vec<ProjectVersion>> =
        cache_get_json_stale_fallback(&remote_cache, &versions_cache_key("p-bundle"));
    assert!(loaded_vers.is_some());
    if let Some(vers) = loaded_vers {
        assert_eq!(vers.len(), 1);
        assert!(vers[0].changelog.is_none());
    }
    Ok(())
}

#[tokio::test]
async fn hover_prefetch_stays_in_hot_slot_without_sqlite_write_until_clicked_and_persisted()
-> Result<(), Box<dyn std::error::Error>> {
    let tmp = TempDirGuard::new("hover_zero_disk")?;
    let cache = Arc::new(RemoteCache::open_in_memory(
        tmp.0.join("images"),
        DEFAULT_MAX_CACHE_BYTES,
    )?);
    let remote_cache = Some(Arc::clone(&cache));
    let registry = PrefetchRegistry::new();
    let l1_cache = CommunityL1Cache::new();
    let base_url = spawn_hover_mock_server().await?;
    let mirror: Arc<dyn MirrorProvider> = Arc::new(LocalMockMirror { base_url });
    let proj_key = project_cache_key("sodium");
    let vers_key = versions_cache_key("sodium");

    // 1. 悬停阶段：persist_to_disk = false，仅写入短期内存热槽，严禁写盘 SQLite
    let hovered = fetch_project_bundle(ProjectBundleRequest {
        http_client: reqwest::Client::new(),
        mirror,
        remote_cache: remote_cache.clone(),
        project_id: "sodium".to_owned(),
        proj_key: proj_key.clone(),
        vers_key: vers_key.clone(),
        proj_slot: CachedSlot::Miss,
        vers_slot: CachedSlot::Miss,
        persist_to_disk: false,
        cancel: CancellationToken::new(),
    })
    .await?;
    assert_eq!(hovered.detail.title, "Sodium");
    assert_eq!(hovered.versions.len(), 1);
    assert!(hovered.versions[0].changelog.is_none());

    registry.put_hover_hot_slot(
        "sodium",
        HoverHotBundle {
            detail: Arc::new(hovered.detail),
            versions: Arc::new(hovered.versions),
            proj_validators: hovered.proj_validators,
            vers_validators: hovered.vers_validators,
        },
    );

    assert!(registry.has_hover_hot_slot("sodium"));
    assert_eq!(cache.stats()?.metadata_count, 0);
    assert!(cache_peek_metadata(&remote_cache, &proj_key, PROJECT_SOFT_TTL).is_miss());
    assert!(cache_peek_metadata(&remote_cache, &vers_key, VERSIONS_SOFT_TTL).is_miss());

    // 2. 点击详情阶段：消费热槽、写入 L1 并单事务落盘 SQLite
    let hot = registry.take_hover_hot_slot("sodium");
    assert!(hot.is_some());
    assert!(!registry.has_hover_hot_slot("sodium"));
    if let Some(hot) = hot {
        l1_cache.put_project(
            "sodium".to_owned(),
            Arc::clone(&hot.detail),
            hot.proj_validators.clone(),
        );
        l1_cache.put_versions(
            "sodium".to_owned(),
            Arc::clone(&hot.versions),
            hot.vers_validators.clone(),
        );
        cache_put_project_bundle(
            &remote_cache,
            "sodium",
            &hot.detail,
            &hot.proj_validators,
            &hot.versions,
            &hot.vers_validators,
        );
    }

    assert!(l1_cache.get_project("sodium", PROJECT_SOFT_TTL).is_fresh());
    assert!(
        l1_cache
            .get_versions("sodium", VERSIONS_SOFT_TTL)
            .is_fresh()
    );
    assert_eq!(cache.stats()?.metadata_count, 2);

    let persisted_proj =
        cache_get_json_with_meta::<ProjectDetail>(&remote_cache, &proj_key, PROJECT_SOFT_TTL);
    assert!(persisted_proj.is_fresh());
    if let Some(proj) = persisted_proj.into_value() {
        assert_eq!(proj.value.title, "Sodium");
        assert_eq!(proj.validators.etag.as_deref(), Some("\"proj-etag-1\""));
    }

    let persisted_vers = cache_get_json_with_meta::<Vec<ProjectVersion>>(
        &remote_cache,
        &vers_key,
        VERSIONS_SOFT_TTL,
    );
    assert!(persisted_vers.is_fresh());
    if let Some(vers) = persisted_vers.into_value() {
        assert_eq!(vers.value.len(), 1);
        assert!(vers.value[0].changelog.is_none());
        assert_eq!(vers.validators.etag.as_deref(), Some("\"vers-etag-1\""));
    }

    Ok(())
}

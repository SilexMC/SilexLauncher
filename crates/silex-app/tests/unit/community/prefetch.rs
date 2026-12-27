use std::fs;
use std::path::PathBuf;

use silex_content::cache::DEFAULT_MAX_CACHE_BYTES;
use uuid::Uuid;

use super::*;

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

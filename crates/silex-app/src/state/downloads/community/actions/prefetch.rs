//! Modrinth 社区资源列表批量预热（`get_projects`）与悬停防抖预取（含 in-flight 去重）。

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use gpui_kit::App;
use silex_content::cache::RemoteCache;
use silex_content::modrinth::{ModrinthClient, ProjectDetail, ProjectVersion};
use tokio::sync::watch;
use tokio_util::sync::CancellationToken;

use crate::runtime::TokioRuntime;
use crate::state::AppState;
use crate::state::downloads::community::actions::cache::{
    PROJECT_CACHE_CATEGORY, PROJECT_SOFT_TTL, VERSIONS_SOFT_TTL, cache_get_json,
    cache_get_json_with_meta, cache_put_json, project_cache_key, versions_cache_key,
};
use crate::state::downloads::community::actions::detail::{
    CachedSlot, ProjectBundleRequest, fetch_project_bundle,
};

/// 单次搜索列表批量预热的最大项目 ID 数量。
pub(super) const BATCH_PREFETCH_LIMIT: usize = 20;

/// 悬停触发预取前的防抖延迟（快速扫过列表不发任何请求）。
const HOVER_PREFETCH_DEBOUNCE: Duration = Duration::from_millis(150);

/// 同时允许在途的悬停预取任务上限（避免弱网带宽拥堵）。
const MAX_CONCURRENT_HOVER_PREFETCH: usize = 2;

/// 悬停预取完成后通过 `watch` 通道广播的结果快照。
#[derive(Debug, Clone)]
pub(crate) enum PrefetchBundleOutcome {
    /// 预取成功，携带最新项目详情、版本列表与变更标记。
    Ready {
        /// 最新的项目详情。
        detail: Box<ProjectDetail>,
        /// 最新的项目版本列表。
        versions: Vec<ProjectVersion>,
        /// 本次预取相对旧缓存是否存在实际内容变更。
        any_changed: bool,
    },
    /// 预取失败或被提前取消，调用方可回退至常规拉取流程。
    Failed,
}

struct InFlightEntry {
    rx: watch::Receiver<Option<PrefetchBundleOutcome>>,
    cancel: CancellationToken,
    order: u64,
    claimed: bool,
}

#[derive(Default)]
struct PrefetchRegistryInner {
    next_order: u64,
    entries: HashMap<String, InFlightEntry>,
}

/// 跨任务共享的在途悬停预取注册表（支持去重、有界并发淘汰与详情页订阅复用）。
#[derive(Default)]
pub(crate) struct PrefetchRegistry {
    inner: Mutex<PrefetchRegistryInner>,
}

/// 在途预取任务的 RAII 守卫；无论正常完成还是提前 Drop，都会广播结果并清理注册表条目。
pub(super) struct InFlightGuard {
    registry: Arc<PrefetchRegistry>,
    project_id: String,
    order: u64,
    cancel: CancellationToken,
    tx: Option<watch::Sender<Option<PrefetchBundleOutcome>>>,
}

impl InFlightGuard {
    /// 获取该在途预取任务的取消令牌。
    pub(super) fn cancel_token(&self) -> CancellationToken {
        self.cancel.clone()
    }

    /// 广播预取结果并从注册表中移除当前条目。
    pub(super) fn complete(mut self, outcome: PrefetchBundleOutcome) {
        self.finish_with(outcome);
    }

    fn finish_with(&mut self, outcome: PrefetchBundleOutcome) {
        if let Some(tx) = self.tx.take() {
            let _ = tx.send(Some(outcome));
        }
        self.registry.remove_if_order(&self.project_id, self.order);
    }
}

impl Drop for InFlightGuard {
    fn drop(&mut self) {
        if self.tx.is_some() {
            self.finish_with(PrefetchBundleOutcome::Failed);
        }
    }
}

impl PrefetchRegistry {
    /// 构造空的在途预取注册表。
    pub(crate) fn new() -> Self {
        Self::default()
    }

    /// 登记一个新的悬停预取任务（若已在途则直接跳过；若达到并发上限则淘汰最早的未认领预取）。
    pub(super) fn register_hover_prefetch(
        self: &Arc<Self>,
        project_id: &str,
    ) -> Option<InFlightGuard> {
        self.register_hover_prefetch_with_limit(project_id, MAX_CONCURRENT_HOVER_PREFETCH)
    }

    fn register_hover_prefetch_with_limit(
        self: &Arc<Self>,
        project_id: &str,
        max_concurrent: usize,
    ) -> Option<InFlightGuard> {
        let mut inner = self.inner.lock().ok()?;
        if inner.entries.contains_key(project_id) {
            return None;
        }
        if inner.entries.len() >= max_concurrent {
            let oldest_unclaimed = inner
                .entries
                .iter()
                .filter(|(_, entry)| !entry.claimed)
                .min_by_key(|(_, entry)| entry.order)
                .map(|(id, _)| id.clone());
            let evict_id = oldest_unclaimed?;
            if let Some(evicted) = inner.entries.remove(&evict_id) {
                evicted.cancel.cancel();
            }
        }

        inner.next_order = inner.next_order.wrapping_add(1);
        let order = inner.next_order;
        let (tx, rx) = watch::channel(None);
        let cancel = CancellationToken::new();
        inner.entries.insert(
            project_id.to_owned(),
            InFlightEntry {
                rx,
                cancel: cancel.clone(),
                order,
                claimed: false,
            },
        );
        Some(InFlightGuard {
            registry: Arc::clone(self),
            project_id: project_id.to_owned(),
            order,
            cancel,
            tx: Some(tx),
        })
    }

    /// 订阅指定 `project_id` 的在途预取并标记为已认领（防止被后续悬停并发上限淘汰）。
    pub(crate) fn subscribe(
        &self,
        project_id: &str,
    ) -> Option<watch::Receiver<Option<PrefetchBundleOutcome>>> {
        let mut inner = self.inner.lock().ok()?;
        let entry = inner.entries.get_mut(project_id)?;
        entry.claimed = true;
        Some(entry.rx.clone())
    }

    fn remove_if_order(&self, project_id: &str, order: u64) {
        if let Ok(mut inner) = self.inner.lock()
            && inner
                .entries
                .get(project_id)
                .is_some_and(|entry| entry.order == order)
        {
            inner.entries.remove(project_id);
        }
    }
}

/// 等待在途预取完成，支持由外部 [`CancellationToken`] 随时中断。
pub(super) async fn wait_for_prefetch(
    mut rx: watch::Receiver<Option<PrefetchBundleOutcome>>,
    cancel: &CancellationToken,
) -> Option<PrefetchBundleOutcome> {
    loop {
        if let Some(outcome) = rx.borrow_and_update().clone() {
            return Some(outcome);
        }
        tokio::select! {
            biased;
            () = cancel.cancelled() => return None,
            changed = rx.changed() => {
                if changed.is_err() {
                    return Some(PrefetchBundleOutcome::Failed);
                }
            }
        }
    }
}

/// 过滤待批量预热的项目 ID：截断至 `limit`、去重并跳过 `remote_cache` 中已是 `Fresh` 的条目。
pub(super) fn filter_batch_prefetch_ids(
    remote_cache: &Option<Arc<RemoteCache>>,
    project_ids: &[String],
    limit: usize,
) -> Vec<String> {
    filter_batch_prefetch_ids_with_ttl(remote_cache, project_ids, limit, PROJECT_SOFT_TTL)
}

fn filter_batch_prefetch_ids_with_ttl(
    remote_cache: &Option<Arc<RemoteCache>>,
    project_ids: &[String],
    limit: usize,
    soft_ttl: Duration,
) -> Vec<String> {
    let mut seen = HashSet::with_capacity(project_ids.len().min(limit));
    let mut missing = Vec::new();
    for raw_id in project_ids {
        let id = raw_id.trim();
        if id.is_empty() || !seen.insert(id.to_owned()) {
            continue;
        }
        if !cache_get_json::<ProjectDetail>(remote_cache, &project_cache_key(id), soft_ttl)
            .is_fresh()
        {
            missing.push(id.to_owned());
        }
        if seen.len() >= limit {
            break;
        }
    }
    missing
}

/// 在后台使用单次 `get_projects` 批量请求预热当前搜索页的缺失/过期项目详情。
pub(super) fn prefetch_search_projects_batch(cx: &mut App, project_ids: Vec<String>) {
    let (http_client, mirror, remote_cache, community) = {
        let app = cx.global::<AppState>();
        (
            app.http_client(),
            app.mirror_provider(),
            app.remote_cache(),
            app.community.clone(),
        )
    };

    let cancel = community.update(cx, |s, _| {
        if project_ids.is_empty() {
            s.cancel_batch_prefetch();
            None
        } else {
            Some(s.reset_batch_prefetch())
        }
    });
    let Some(cancel) = cancel else {
        return;
    };

    let Some(task) = TokioRuntime::spawn(cx, async move {
        if cancel.is_cancelled() {
            return;
        }
        let missing_ids =
            filter_batch_prefetch_ids(&remote_cache, &project_ids, BATCH_PREFETCH_LIMIT);
        if missing_ids.is_empty() || cancel.is_cancelled() {
            return;
        }

        let api = ModrinthClient::new(http_client).with_mirror_provider(mirror);
        match api.get_projects(&missing_ids, cancel).await {
            Ok(projects) => {
                for proj in &projects {
                    cache_put_json(
                        &remote_cache,
                        &project_cache_key(&proj.id),
                        PROJECT_CACHE_CATEGORY,
                        proj,
                    );
                }
            }
            Err(err) if err.is_cancelled() => {}
            Err(err) => {
                tracing::debug!(
                    %err,
                    count = missing_ids.len(),
                    "batch modrinth project prefetch failed"
                );
            }
        }
    }) else {
        return;
    };
    task.detach();
}

/// 取消尚未触发的悬停预取防抖定时器（不取消已在途的预取请求）。
pub(crate) fn cancel_hover_prefetch_debounce(cx: &mut App) {
    let community = cx.global::<AppState>().community.clone();
    community.update(cx, |s, _| s.cancel_hover_prefetch_debounce());
}

/// 为悬停行安排 150ms 防抖预取：若项目详情或版本列表未处于 `Fresh` 缓存态，则后台并发拉取并去重。
pub(crate) fn schedule_hover_prefetch(cx: &mut App, project_id: String) {
    let trimmed = project_id.trim();
    if trimmed.is_empty() {
        cancel_hover_prefetch_debounce(cx);
        return;
    }
    let project_id = trimmed.to_owned();

    let (http_client, mirror, remote_cache, community) = {
        let app = cx.global::<AppState>();
        (
            app.http_client(),
            app.mirror_provider(),
            app.remote_cache(),
            app.community.clone(),
        )
    };

    let (debounce_cancel, registry) = community.update(cx, |s, _| {
        (
            s.reset_hover_prefetch_debounce(),
            Arc::clone(&s.prefetch_registry),
        )
    });

    let Some(task) = TokioRuntime::spawn(cx, async move {
        tokio::select! {
            biased;
            () = debounce_cancel.cancelled() => return,
            () = tokio::time::sleep(HOVER_PREFETCH_DEBOUNCE) => {}
        }
        if debounce_cancel.is_cancelled() {
            return;
        }

        let proj_key = project_cache_key(&project_id);
        let vers_key = versions_cache_key(&project_id);
        let proj_lookup =
            cache_get_json_with_meta::<ProjectDetail>(&remote_cache, &proj_key, PROJECT_SOFT_TTL);
        let vers_lookup = cache_get_json_with_meta::<Vec<ProjectVersion>>(
            &remote_cache,
            &vers_key,
            VERSIONS_SOFT_TTL,
        );
        if proj_lookup.is_fresh() && vers_lookup.is_fresh() {
            return;
        }

        let Some(guard) = registry.register_hover_prefetch(&project_id) else {
            return;
        };
        let fetch_cancel = guard.cancel_token();

        let result = fetch_project_bundle(ProjectBundleRequest {
            http_client,
            mirror,
            remote_cache,
            project_id: project_id.clone(),
            proj_key,
            vers_key,
            proj_slot: CachedSlot::from(proj_lookup),
            vers_slot: CachedSlot::from(vers_lookup),
            cancel: fetch_cancel,
        })
        .await;

        match result {
            Ok(bundle) => {
                guard.complete(PrefetchBundleOutcome::Ready {
                    detail: Box::new(bundle.detail),
                    versions: bundle.versions,
                    any_changed: bundle.any_changed,
                });
            }
            Err(err) => {
                if !err.is_cancelled() {
                    tracing::debug!(
                        %err,
                        project_id = %project_id,
                        "hover modrinth project prefetch failed"
                    );
                }
                guard.complete(PrefetchBundleOutcome::Failed);
            }
        }
    }) else {
        return;
    };
    task.detach();
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::PathBuf;

    use silex_content::cache::DEFAULT_MAX_CACHE_BYTES;
    use uuid::Uuid;

    use super::*;

    struct TempDirGuard(PathBuf);

    impl TempDirGuard {
        fn new(prefix: &str) -> std::io::Result<Self> {
            let dir =
                std::env::temp_dir().join(format!("silex_prefetch_{prefix}_{}", Uuid::new_v4()));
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
}

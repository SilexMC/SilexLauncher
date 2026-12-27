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
#[path = "../../../../../tests/unit/community/prefetch.rs"]
mod tests;

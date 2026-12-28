//! 跨任务共享的在途元数据单飞注册表（Singleflight）与有界悬停内存热槽（LRU）。

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use silex_content::modrinth::{CacheValidators, ProjectDetail, ProjectVersion};
use tokio::sync::watch;
use tokio_util::sync::CancellationToken;

/// 同时允许在途的悬停预取任务上限（避免弱网带宽拥堵）。
pub(super) const MAX_CONCURRENT_HOVER_PREFETCH: usize = 2;

/// 悬停短期内存热槽最大容量（有界 LRU，离页路由 GC 时一并释放，绝不直接写盘）。
pub(crate) const HOVER_HOT_SLOT_CAPACITY: usize = 8;

/// 悬停预取后暂存在内存热槽中的项目详情与版本列表快照。
#[derive(Debug, Clone)]
pub(crate) struct HoverHotBundle {
    /// 拉取到的项目详情。
    pub(crate) detail: Arc<ProjectDetail>,
    /// 拉取到的项目版本列表（已清空 `changelog`）。
    pub(crate) versions: Arc<Vec<ProjectVersion>>,
    /// 项目详情对应的 HTTP 验证器。
    pub(crate) proj_validators: CacheValidators,
    /// 版本列表对应的 HTTP 验证器。
    pub(crate) vers_validators: CacheValidators,
}

/// 在途预取或详情拉取完成后通过 `watch` 通道广播的结果快照。
#[derive(Debug, Clone)]
pub(crate) enum PrefetchBundleOutcome {
    /// 拉取成功，携带最新项目详情、版本列表与变更标记。
    Ready {
        /// 最新的项目详情。
        detail: Box<ProjectDetail>,
        /// 最新的项目版本列表。
        versions: Vec<ProjectVersion>,
        /// 本次拉取相对旧缓存是否存在实际内容变更。
        any_changed: bool,
    },
    /// 拉取失败或被提前取消，调用方可回退至常规拉取流程。
    Failed,
}

/// 元数据单飞（Singleflight）认领结果：决定当前调用方作为发起者执行还是订阅复用已有在途请求。
pub(in crate::state::downloads::community::actions) enum SingleflightSlot {
    /// 当前调用方成为该 `project_id` 的唯一网络请求发起者。
    Leader(InFlightGuard),
    /// 该 `project_id` 已有在途请求，当前调用方直接订阅复用其结果。
    Subscriber(watch::Receiver<Option<PrefetchBundleOutcome>>),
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
    next_hot_order: u64,
    hot_slots: HashMap<String, (u64, HoverHotBundle)>,
}

/// 跨任务共享的在途元数据单飞注册表与有界悬停内存热槽（支持去重、并发淘汰与详情页订阅复用）。
#[derive(Default)]
pub(crate) struct PrefetchRegistry {
    inner: Mutex<PrefetchRegistryInner>,
}

/// 在途拉取任务的 RAII 守卫；无论正常完成还是提前 Drop，都会广播结果并清理注册表条目。
pub(in crate::state::downloads::community::actions) struct InFlightGuard {
    registry: Arc<PrefetchRegistry>,
    project_id: String,
    order: u64,
    cancel: CancellationToken,
    tx: Option<watch::Sender<Option<PrefetchBundleOutcome>>>,
}

impl InFlightGuard {
    /// 获取该在途任务的取消令牌。
    pub(in crate::state::downloads::community::actions) fn cancel_token(
        &self,
    ) -> CancellationToken {
        self.cancel.clone()
    }

    /// 广播拉取结果并从注册表中移除当前条目。
    pub(in crate::state::downloads::community::actions) fn complete(
        mut self,
        outcome: PrefetchBundleOutcome,
    ) {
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
    /// 构造空的在途单飞注册表与悬停内存热槽。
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
        Some(self.insert_entry(&mut inner, project_id, false))
    }

    /// 泛化单飞入口：若指定 `project_id` 已有在途请求则标记已认领并订阅复用，否则登记新的发起者守卫。
    pub(in crate::state::downloads::community::actions) fn acquire_or_subscribe(
        self: &Arc<Self>,
        project_id: &str,
    ) -> Option<SingleflightSlot> {
        let mut inner = self.inner.lock().ok()?;
        if let Some(entry) = inner.entries.get_mut(project_id) {
            entry.claimed = true;
            return Some(SingleflightSlot::Subscriber(entry.rx.clone()));
        }
        Some(SingleflightSlot::Leader(
            self.insert_entry(&mut inner, project_id, true),
        ))
    }

    /// 订阅指定 `project_id` 的在途预取并标记为已认领（防止被后续悬停并发上限淘汰）。
    #[allow(dead_code)]
    pub(crate) fn subscribe(
        &self,
        project_id: &str,
    ) -> Option<watch::Receiver<Option<PrefetchBundleOutcome>>> {
        let mut inner = self.inner.lock().ok()?;
        let entry = inner.entries.get_mut(project_id)?;
        entry.claimed = true;
        Some(entry.rx.clone())
    }

    /// 将悬停预取结果写入有界 LRU 内存热槽（容量 [`HOVER_HOT_SLOT_CAPACITY`]，绝不写盘）。
    pub(crate) fn put_hover_hot_slot(&self, project_id: &str, bundle: HoverHotBundle) {
        self.put_hover_hot_slot_with_capacity(project_id, bundle, HOVER_HOT_SLOT_CAPACITY);
    }

    /// 使用指定容量将悬停预取结果写入有界 LRU 内存热槽（便于单元测试验证淘汰行为）。
    pub(crate) fn put_hover_hot_slot_with_capacity(
        &self,
        project_id: &str,
        bundle: HoverHotBundle,
        capacity: usize,
    ) {
        let Ok(mut inner) = self.inner.lock() else {
            return;
        };
        let cap = capacity.max(1);
        inner.next_hot_order = inner.next_hot_order.wrapping_add(1);
        let order = inner.next_hot_order;
        if let Some(slot) = inner.hot_slots.get_mut(project_id) {
            *slot = (order, bundle);
            return;
        }
        if inner.hot_slots.len() >= cap
            && let Some(oldest_id) = inner
                .hot_slots
                .iter()
                .min_by_key(|(_, (ord, _))| *ord)
                .map(|(id, _)| id.clone())
        {
            inner.hot_slots.remove(&oldest_id);
        }
        inner
            .hot_slots
            .insert(project_id.to_owned(), (order, bundle));
    }

    /// 消费并取出指定 `project_id` 的悬停内存热槽快照（点击打开详情时调用）。
    pub(crate) fn take_hover_hot_slot(&self, project_id: &str) -> Option<HoverHotBundle> {
        let mut inner = self.inner.lock().ok()?;
        inner.hot_slots.remove(project_id).map(|(_, bundle)| bundle)
    }

    /// 检查指定 `project_id` 是否已命中悬停内存热槽（命中时刷新其 LRU 访问顺序）。
    pub(crate) fn has_hover_hot_slot(&self, project_id: &str) -> bool {
        let Ok(mut inner) = self.inner.lock() else {
            return false;
        };
        let next = inner.next_hot_order.wrapping_add(1);
        if let Some((order, _)) = inner.hot_slots.get_mut(project_id) {
            *order = next;
            inner.next_hot_order = next;
            true
        } else {
            false
        }
    }

    /// 清空悬停内存热槽并归还内存（离页路由 GC 与清空缓存时调用）。
    pub(crate) fn clear_hover_hot_slots(&self) {
        if let Ok(mut inner) = self.inner.lock() {
            inner.hot_slots.clear();
            inner.hot_slots.shrink_to_fit();
        }
    }

    fn insert_entry(
        self: &Arc<Self>,
        inner: &mut PrefetchRegistryInner,
        project_id: &str,
        claimed: bool,
    ) -> InFlightGuard {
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
                claimed,
            },
        );
        InFlightGuard {
            registry: Arc::clone(self),
            project_id: project_id.to_owned(),
            order,
            cancel,
            tx: Some(tx),
        }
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

/// 等待在途单飞拉取完成，支持由外部 [`CancellationToken`] 随时中断。
pub(in crate::state::downloads::community::actions) async fn wait_for_prefetch(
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

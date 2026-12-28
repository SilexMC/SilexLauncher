//! 社区模块轻量有界 L1 内存热缓存（`ProjectDetail` / `ProjectVersion` / `SearchResult`）。

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use silex_content::cache::CacheLookup;
use silex_content::modrinth::{CacheValidators, ProjectDetail, ProjectVersion, SearchResult};

/// L1 内存热缓存中项目详情与版本列表的最大条目数。
pub(crate) const L1_PROJECT_DETAIL_CAPACITY: usize = 32;

/// L1 内存热缓存中搜索结果分页的最大条目数。
pub(crate) const L1_SEARCH_RESULT_CAPACITY: usize = 8;

/// L1 缓存单条记录，附带写入时间与 HTTP 条件验证器以支持软 TTL 与条件刷新。
#[derive(Debug)]
pub(crate) struct L1Entry<T> {
    /// 共享只读数据快照。
    pub(crate) value: Arc<T>,
    /// 关联的 HTTP `ETag` / `Last-Modified` 验证器。
    pub(crate) validators: CacheValidators,
    /// 写入或最近一次 304 校验通过的单调时钟时间。
    stored_at: Instant,
}

impl<T> Clone for L1Entry<T> {
    fn clone(&self) -> Self {
        Self {
            value: Arc::clone(&self.value),
            validators: self.validators.clone(),
            stored_at: self.stored_at,
        }
    }
}

/// 轻量级有界 LRU 映射（适用于小容量热缓存，无第三方依赖）。
#[derive(Debug)]
struct BoundedLru<V> {
    capacity: usize,
    next_order: u64,
    entries: HashMap<String, (u64, V)>,
}

impl<V> BoundedLru<V> {
    fn new(capacity: usize) -> Self {
        Self {
            capacity: capacity.max(1),
            next_order: 0,
            entries: HashMap::with_capacity(capacity.min(64)),
        }
    }

    fn get_mut(&mut self, key: &str) -> Option<&mut V> {
        let next = self.next_order.wrapping_add(1);
        let (order, val) = self.entries.get_mut(key)?;
        self.next_order = next;
        *order = next;
        Some(val)
    }

    fn insert(&mut self, key: String, value: V) {
        self.next_order = self.next_order.wrapping_add(1);
        let order = self.next_order;
        if let Some(slot) = self.entries.get_mut(&key) {
            *slot = (order, value);
            return;
        }
        if self.entries.len() >= self.capacity
            && let Some(oldest_key) = self
                .entries
                .iter()
                .min_by_key(|(_, (ord, _))| *ord)
                .map(|(k, _)| k.clone())
        {
            self.entries.remove(&oldest_key);
        }
        self.entries.insert(key, (order, value));
    }

    fn clear(&mut self) {
        self.entries.clear();
        self.entries.shrink_to_fit();
    }

    #[allow(dead_code)]
    fn len(&self) -> usize {
        self.entries.len()
    }
}

struct CommunityL1CacheInner {
    projects: BoundedLru<L1Entry<ProjectDetail>>,
    versions: BoundedLru<L1Entry<Vec<ProjectVersion>>>,
    searches: BoundedLru<L1Entry<SearchResult>>,
}

/// 跨线程共享的社区模块 L1 内存热缓存（离页路由 GC 与清空缓存时主动释放）。
pub(crate) struct CommunityL1Cache {
    inner: Mutex<CommunityL1CacheInner>,
}

impl Default for CommunityL1Cache {
    fn default() -> Self {
        Self::new()
    }
}

impl CommunityL1Cache {
    /// 构造默认容量的社区 L1 内存热缓存。
    pub(crate) fn new() -> Self {
        Self::with_capacities(L1_PROJECT_DETAIL_CAPACITY, L1_SEARCH_RESULT_CAPACITY)
    }

    /// 构造指定容量的社区 L1 内存热缓存（供测试或自定义配额使用）。
    pub(crate) fn with_capacities(project_capacity: usize, search_capacity: usize) -> Self {
        Self {
            inner: Mutex::new(CommunityL1CacheInner {
                projects: BoundedLru::new(project_capacity),
                versions: BoundedLru::new(project_capacity),
                searches: BoundedLru::new(search_capacity),
            }),
        }
    }

    /// 查询项目详情 L1 缓存并按 `soft_ttl` 判断新鲜度。
    pub(crate) fn get_project(
        &self,
        project_id: &str,
        soft_ttl: Duration,
    ) -> CacheLookup<L1Entry<ProjectDetail>> {
        let Ok(mut inner) = self.inner.lock() else {
            return CacheLookup::Miss;
        };
        lookup_l1(&mut inner.projects, project_id, soft_ttl)
    }

    /// 写入或更新项目详情 L1 缓存。
    pub(crate) fn put_project(
        &self,
        project_id: String,
        value: Arc<ProjectDetail>,
        validators: CacheValidators,
    ) {
        if let Ok(mut inner) = self.inner.lock() {
            inner.projects.insert(
                project_id,
                L1Entry {
                    value,
                    validators,
                    stored_at: Instant::now(),
                },
            );
        }
    }

    /// 查询项目版本列表 L1 缓存并按 `soft_ttl` 判断新鲜度。
    pub(crate) fn get_versions(
        &self,
        project_id: &str,
        soft_ttl: Duration,
    ) -> CacheLookup<L1Entry<Vec<ProjectVersion>>> {
        let Ok(mut inner) = self.inner.lock() else {
            return CacheLookup::Miss;
        };
        lookup_l1(&mut inner.versions, project_id, soft_ttl)
    }

    /// 写入或更新项目版本列表 L1 缓存。
    pub(crate) fn put_versions(
        &self,
        project_id: String,
        value: Arc<Vec<ProjectVersion>>,
        validators: CacheValidators,
    ) {
        if let Ok(mut inner) = self.inner.lock() {
            inner.versions.insert(
                project_id,
                L1Entry {
                    value,
                    validators,
                    stored_at: Instant::now(),
                },
            );
        }
    }

    /// 查询搜索结果分页 L1 缓存并按 `soft_ttl` 判断新鲜度。
    pub(crate) fn get_search(
        &self,
        cache_key: &str,
        soft_ttl: Duration,
    ) -> CacheLookup<L1Entry<SearchResult>> {
        let Ok(mut inner) = self.inner.lock() else {
            return CacheLookup::Miss;
        };
        lookup_l1(&mut inner.searches, cache_key, soft_ttl)
    }

    /// 写入或更新搜索结果分页 L1 缓存。
    pub(crate) fn put_search(
        &self,
        cache_key: String,
        value: Arc<SearchResult>,
        validators: CacheValidators,
    ) {
        if let Ok(mut inner) = self.inner.lock() {
            inner.searches.insert(
                cache_key,
                L1Entry {
                    value,
                    validators,
                    stored_at: Instant::now(),
                },
            );
        }
    }

    /// 收到 HTTP `304 Not Modified` 后刷新搜索结果 L1 缓存时间戳与验证器。
    pub(crate) fn touch_search(
        &self,
        cache_key: &str,
        etag: Option<String>,
        last_modified: Option<String>,
    ) {
        if let Ok(mut inner) = self.inner.lock()
            && let Some(entry) = inner.searches.get_mut(cache_key)
        {
            refresh_entry(entry, etag, last_modified);
        }
    }

    /// 清空全部社区 L1 内存热缓存并归还哈希表容量。
    pub(crate) fn clear(&self) {
        if let Ok(mut inner) = self.inner.lock() {
            inner.projects.clear();
            inner.versions.clear();
            inner.searches.clear();
        }
    }
}

fn lookup_l1<T>(
    lru: &mut BoundedLru<L1Entry<T>>,
    key: &str,
    soft_ttl: Duration,
) -> CacheLookup<L1Entry<T>> {
    let Some(entry) = lru.get_mut(key) else {
        return CacheLookup::Miss;
    };
    let cloned = entry.clone();
    if !soft_ttl.is_zero() && entry.stored_at.elapsed() < soft_ttl {
        CacheLookup::Fresh(cloned)
    } else {
        CacheLookup::Stale(cloned)
    }
}

fn refresh_entry<T>(entry: &mut L1Entry<T>, etag: Option<String>, last_modified: Option<String>) {
    entry.stored_at = Instant::now();
    if etag.is_some() {
        entry.validators.etag = etag;
    }
    if last_modified.is_some() {
        entry.validators.last_modified = last_modified;
    }
}

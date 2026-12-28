//! 社区图标 L1 内存 LRU 缓存与 GPUI 图片资产引用计数管理。

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use gpui_kit::{App, Image};

/// 已解码的社区/资源图标句柄及是否需要纯白底色衬托。
#[derive(Clone)]
pub struct CachedIcon {
    /// 已解码图片句柄。
    pub image: Arc<Image>,
    /// 是否需要浅色底衬。
    pub light_backdrop: bool,
}

impl CachedIcon {
    /// 构造图标缓存条目。
    pub fn new(image: Arc<Image>, light_backdrop: bool) -> Self {
        Self {
            image,
            light_backdrop,
        }
    }
}

/// L1 内存图标 LRU 缓存默认容量上限（条目数）。
pub(crate) const ICON_LRU_CAPACITY: usize = 128;

/// 图标拉取失败后的退避冷却时长（避免不可达图标在界面重绘时循环重试）。
pub(crate) const ICON_FAILURE_BACKOFF: Duration = Duration::from_secs(30);

struct LruEntry {
    icon: CachedIcon,
    last_used: AtomicU64,
}

/// 绑定容量上限的 L1 内存图标 LRU 缓存（支持在只读视图渲染期间无锁更新访问序号）。
pub struct IconLruCache {
    capacity: usize,
    clock: AtomicU64,
    entries: HashMap<String, LruEntry>,
}

impl IconLruCache {
    /// 构造指定容量上限的 L1 图标 LRU 缓存（容量最小钳制为 1）。
    pub fn new(capacity: usize) -> Self {
        Self {
            capacity: capacity.max(1),
            clock: AtomicU64::new(1),
            entries: HashMap::new(),
        }
    }

    fn next_tick(&self) -> u64 {
        self.clock.fetch_add(1, Ordering::Relaxed)
    }

    /// 读取已缓存的图标句柄并刷新其最近使用序号。
    pub fn get(&self, url: &str) -> Option<CachedIcon> {
        let entry = self.entries.get(url)?;
        entry.last_used.store(self.next_tick(), Ordering::Relaxed);
        Some(entry.icon.clone())
    }

    /// 检查指定 URL 是否已在 L1 缓存中。
    pub fn contains(&self, url: &str) -> bool {
        self.entries.contains_key(url)
    }

    /// 写入或刷新图标缓存条目；若替换同键旧值或满容淘汰最久未使用条目，返回被移出的旧条目。
    pub fn insert(&mut self, url: String, icon: CachedIcon) -> Option<CachedIcon> {
        let tick = self.next_tick();
        if let Some(existing) = self.entries.get_mut(&url) {
            let replaced = std::mem::replace(&mut existing.icon, icon);
            existing.last_used.store(tick, Ordering::Relaxed);
            return Some(replaced);
        }

        let evicted = if self.entries.len() >= self.capacity {
            self.entries
                .iter()
                .min_by_key(|(_, entry)| entry.last_used.load(Ordering::Relaxed))
                .map(|(k, _)| k.clone())
                .and_then(|evict_key| self.entries.remove(&evict_key))
                .map(|entry| entry.icon)
        } else {
            None
        };

        self.entries.insert(
            url,
            LruEntry {
                icon,
                last_used: AtomicU64::new(tick),
            },
        );
        evicted
    }

    /// 写入或刷新图标缓存条目并精确维护 GPUI 图片资产引用计数（先 claim 新图，再 release 旧图）。
    pub(crate) fn insert_with_cx(&mut self, url: String, icon: CachedIcon, cx: &mut App) {
        icon.image.claim_asset(cx);
        if let Some(removed) = self.insert(url, icon) {
            removed.image.release_asset(cx);
        }
    }

    /// 清空全部 L1 缓存条目并返回被移除的条目列表。
    pub fn clear(&mut self) -> Vec<CachedIcon> {
        self.entries.drain().map(|(_, entry)| entry.icon).collect()
    }

    /// 清空全部 L1 缓存条目并释放所有已登记的 GPUI 图片资产引用。
    pub(crate) fn clear_with_cx(&mut self, cx: &mut App) {
        for removed in self.clear() {
            removed.image.release_asset(cx);
        }
    }

    /// 返回当前已缓存的条目数。
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// 返回 L1 缓存是否为空。
    #[allow(dead_code)]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

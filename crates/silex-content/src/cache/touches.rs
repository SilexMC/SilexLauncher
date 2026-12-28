//! 内存合并 LRU Touch 队列（读路径零写盘、零写锁争用）。
//!
//! - 元数据读命中记录 `last_accessed_at` 与 `hit_delta`，同键合并为一条记录（5 分钟窗口内合并）；
//! - 图片读命中记录 `last_accessed_at`，同一 `url_hash` 在 1 小时节流窗口内仅刷盘一次；
//! - 写盘时先取出待刷批次并释放内存锁，再在写连接单事务中批量执行 SQL `UPDATE`，彻底避免锁嵌套。

use std::collections::HashMap;
use std::sync::Mutex;

use rusqlite::{Connection, params};

use crate::error::{ContentError, Result};

/// 元数据热度合并时间窗口（5 分钟）。
pub(crate) const METADATA_TOUCH_WINDOW_SECS: i64 = 5 * 60;

/// 图片访问时间刷盘节流窗口（1 小时）。
pub(crate) const IMAGE_TOUCH_THROTTLE_SECS: i64 = 60 * 60;

/// 图片节流表最大缓存键数量（超过时清理已过期条目，防止长时间运行内存无限增长）。
const MAX_IMAGE_THROTTLE_ENTRIES: usize = 4_096;

/// 单条待刷元数据热度增量。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct MetadataTouch {
    /// 合并窗口内最新的访问时间戳（Unix 秒）。
    pub last_accessed_at: i64,
    /// 待累加的命中次数增量。
    pub hit_delta: u64,
}

/// 待刷盘的批次快照（已从内存队列移出，可在无内存锁状态下写入 SQLite）。
#[derive(Debug, Default)]
pub(crate) struct PendingTouchBatch {
    /// 待刷元数据条目：`cache_key -> MetadataTouch`。
    pub metadata: HashMap<String, MetadataTouch>,
    /// 待刷图片条目：`url_hash -> last_accessed_at`。
    pub images: HashMap<String, i64>,
}

impl PendingTouchBatch {
    /// 判断批次是否完全为空。
    pub(crate) fn is_empty(&self) -> bool {
        self.metadata.is_empty() && self.images.is_empty()
    }
}

/// 内存待刷 LRU Touch 聚合器。
#[derive(Debug, Default)]
pub(crate) struct PendingTouches {
    metadata: HashMap<String, MetadataTouch>,
    images: HashMap<String, i64>,
    /// 记录各 `url_hash` 最近一次已刷盘的时间戳，用于 1 小时节流。
    image_last_flushed: HashMap<String, i64>,
}

impl PendingTouches {
    /// 记录一次元数据读命中：同键合并为一条记录，累加 `hit_delta` 并更新最新访问时间。
    ///
    /// 在 5 分钟合并窗口内连续访问同键时保持单条待刷记录；跨窗口再次访问且尚未刷盘时同样合并更新。
    pub(crate) fn record_metadata(&mut self, key: &str, now: i64) {
        if let Some(entry) = self.metadata.get_mut(key) {
            entry.hit_delta = entry.hit_delta.saturating_add(1);
            if now >= entry.last_accessed_at {
                let within_window =
                    now.saturating_sub(entry.last_accessed_at) < METADATA_TOUCH_WINDOW_SECS;
                if within_window || now > entry.last_accessed_at {
                    entry.last_accessed_at = now;
                }
            }
        } else {
            self.metadata.insert(
                key.to_owned(),
                MetadataTouch {
                    last_accessed_at: now,
                    hit_delta: 1,
                },
            );
        }
    }

    /// 记录一次图片缓存读命中（1 小时节流窗口内已刷盘的同图跳过入队）。
    pub(crate) fn record_image(&mut self, url_hash: &str, now: i64) {
        if let Some(&last_flushed) = self.image_last_flushed.get(url_hash)
            && now.saturating_sub(last_flushed) < IMAGE_TOUCH_THROTTLE_SECS
        {
            return;
        }
        if let Some(ts) = self.images.get_mut(url_hash) {
            if now > *ts {
                *ts = now;
            }
        } else {
            self.images.insert(url_hash.to_owned(), now);
        }
    }

    /// 移除指定元数据键的待刷记录（用于损坏行自愈删除等场景）。
    pub(crate) fn remove_metadata(&mut self, key: &str) {
        self.metadata.remove(key);
    }

    /// 移除指定图片哈希的待刷与节流记录（用于图片记录删除/自愈场景）。
    pub(crate) fn remove_image(&mut self, url_hash: &str) {
        self.images.remove(url_hash);
        self.image_last_flushed.remove(url_hash);
    }

    /// 清空全部待刷队列与节流缓存（用于 `clear_all`）。
    pub(crate) fn clear(&mut self) {
        self.metadata.clear();
        self.images.clear();
        self.image_last_flushed.clear();
    }

    /// 取出当前全部待刷条目并同步记录图片节流时间戳。
    pub(crate) fn take_batch(&mut self, now: i64) -> PendingTouchBatch {
        if self.metadata.is_empty() && self.images.is_empty() {
            return PendingTouchBatch::default();
        }

        let metadata = std::mem::take(&mut self.metadata);
        let images = std::mem::take(&mut self.images);

        if !images.is_empty() {
            for (hash, &ts) in &images {
                self.image_last_flushed.insert(hash.clone(), ts);
            }
            if self.image_last_flushed.len() > MAX_IMAGE_THROTTLE_ENTRIES {
                self.image_last_flushed
                    .retain(|_, &mut ts| now.saturating_sub(ts) < IMAGE_TOUCH_THROTTLE_SECS);
                if self.image_last_flushed.len() > MAX_IMAGE_THROTTLE_ENTRIES {
                    self.image_last_flushed.clear();
                }
            }
        }

        PendingTouchBatch { metadata, images }
    }
}

/// 将内存待刷队列取出并在写连接单事务中批量写入 SQLite，返回实际更新的行数。
///
/// 锁顺序严格保证：先获取 `pending_touches` 锁取出批次并立即释放，再获取 `write_conn` 锁，
/// 绝不同时持有两把锁。
pub(crate) fn flush_pending_touches_inner(
    write_conn: &Mutex<Connection>,
    pending_touches: &Mutex<PendingTouches>,
    now: i64,
) -> Result<usize> {
    let batch = {
        let mut guard = pending_touches
            .lock()
            .map_err(|_| ContentError::DatabaseLock)?;
        guard.take_batch(now)
    };

    if batch.is_empty() {
        return Ok(0);
    }

    let mut conn = write_conn.lock().map_err(|_| ContentError::DatabaseLock)?;
    let tx = conn.transaction()?;
    let mut updated = 0usize;

    if !batch.metadata.is_empty() {
        let mut stmt = tx.prepare(
            r#"
            UPDATE metadata_cache
            SET last_accessed_at = MAX(last_accessed_at, ?2),
                hit_count = hit_count + ?3
            WHERE cache_key = ?1
            "#,
        )?;
        for (key, touch) in &batch.metadata {
            let delta = touch.hit_delta.min(i64::MAX as u64) as i64;
            updated = updated.saturating_add(stmt.execute(params![
                key,
                touch.last_accessed_at,
                delta
            ])?);
        }
    }

    if !batch.images.is_empty() {
        let mut stmt = tx.prepare(
            r#"
            UPDATE image_cache
            SET last_accessed_at = MAX(last_accessed_at, ?2)
            WHERE url_hash = ?1
            "#,
        )?;
        for (url_hash, &last_accessed_at) in &batch.images {
            updated = updated.saturating_add(stmt.execute(params![url_hash, last_accessed_at])?);
        }
    }

    tx.commit()?;
    Ok(updated)
}

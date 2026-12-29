//! 淘汰候选记录拉取、近似 GDSF 价值评分排序与单事务批量删除辅助。

use rusqlite::{Connection, params};

use crate::cache::storage::counters::UsageCounters;
use crate::cache::types::EvictionReport;
use crate::error::Result;

/// 价值感知淘汰单批候选窗口大小，避免全表读入堆内存。
const VALUE_CANDIDATE_WINDOW: i64 = 256;

/// 图片 LRU 淘汰单批查询上限。
const IMAGE_EVICT_BATCH_LIMIT: i64 = 64;

/// 价值分时间衰减尺度（1 小时）。
const RECENCY_DECAY_WINDOW_SECS: f64 = 3600.0;

/// 参与价值感知淘汰排序的元数据候选记录。
pub(super) struct MetadataCandidate {
    pub cache_key: String,
    pub category: String,
    pub size_bytes: u64,
    pub raw_size_bytes: u64,
    pub last_accessed_at: i64,
    pub hit_count: u64,
    pub pinned: bool,
}

/// 计算近似 GDSF（频次 * 时间衰减 / 体积）价值分；分值越低越优先被淘汰。
#[cfg_attr(not(test), allow(dead_code))]
pub(crate) fn value_score(hit_count: u64, last_accessed_at: i64, size_bytes: u64, now: i64) -> f64 {
    let freq = hit_count.max(1) as f64;
    let age_secs = now.saturating_sub(last_accessed_at).max(0) as f64;
    let recency = 1.0 / (1.0 + age_secs / RECENCY_DECAY_WINDOW_SECS);
    let size_cost = size_bytes.max(64) as f64;
    (freq * recency) / size_cost
}

/// 按 `pinned ASC`、近似 GDSF 价值分升序、`cache_key ASC` 确定性排序候选条目。
pub(super) fn sort_candidates_by_value(candidates: &mut [MetadataCandidate], now: i64) {
    candidates.sort_by(|a, b| {
        a.pinned
            .cmp(&b.pinned)
            .then_with(|| {
                let sa = value_score(a.hit_count, a.last_accessed_at, a.size_bytes, now);
                let sb = value_score(b.hit_count, b.last_accessed_at, b.size_bytes, now);
                sa.total_cmp(&sb)
            })
            .then_with(|| a.cache_key.cmp(&b.cache_key))
    });
}

/// 从指定分类与 `pinned` 状态拉取最多 `VALUE_CANDIDATE_WINDOW` 条候选记录。
pub(super) fn fetch_category_candidates(
    conn: &Connection,
    category: &str,
    pinned: bool,
) -> Result<Vec<MetadataCandidate>> {
    let mut stmt = conn.prepare(
        r#"
        SELECT cache_key, category, size_bytes, raw_size_bytes, last_accessed_at, hit_count, pinned
        FROM metadata_cache
        WHERE category = ?1 AND pinned = ?2
        ORDER BY last_accessed_at ASC, cache_key ASC
        LIMIT ?3
        "#,
    )?;
    let rows = stmt.query_map(
        params![category, i64::from(pinned), VALUE_CANDIDATE_WINDOW],
        |row| {
            Ok(MetadataCandidate {
                cache_key: row.get(0)?,
                category: row.get(1)?,
                size_bytes: row.get::<_, i64>(2)?.max(0) as u64,
                raw_size_bytes: row.get::<_, i64>(3)?.max(0) as u64,
                last_accessed_at: row.get(4)?,
                hit_count: row.get::<_, i64>(5)?.max(1) as u64,
                pinned: row.get::<_, i64>(6)? != 0,
            })
        },
    )?;
    rows.collect::<rusqlite::Result<Vec<_>>>()
        .map_err(Into::into)
}

/// 在单事务中删除选中的元数据候选条目并同步扣减内存计数器与更新淘汰报告。
pub(super) fn delete_metadata_candidates(
    conn: &mut Connection,
    counters: &mut UsageCounters,
    items: &[MetadataCandidate],
    report: &mut EvictionReport,
) -> Result<()> {
    let tx = conn.transaction()?;
    {
        let mut stmt = tx.prepare("DELETE FROM metadata_cache WHERE cache_key = ?1")?;
        for item in items {
            stmt.execute(params![item.cache_key])?;
        }
    }
    tx.commit()?;

    for item in items {
        counters.remove_metadata(&item.category, item.size_bytes, item.raw_size_bytes);
        report.freed_bytes = report.freed_bytes.saturating_add(item.size_bytes);
    }
    report.evicted_metadata += items.len();
    Ok(())
}

/// 查询最旧的一批图片条目 `(url_hash, rel_path, size_bytes)`。
pub(super) fn fetch_oldest_image_batch(conn: &Connection) -> Result<Vec<(String, String, u64)>> {
    let mut stmt = conn.prepare(
        "SELECT url_hash, rel_path, size_bytes FROM image_cache \
         ORDER BY last_accessed_at ASC, url_hash ASC LIMIT ?1",
    )?;
    let rows = stmt.query_map(params![IMAGE_EVICT_BATCH_LIMIT], |row| {
        Ok((
            row.get(0)?,
            row.get(1)?,
            row.get::<_, i64>(2)?.max(0) as u64,
        ))
    })?;
    rows.collect::<rusqlite::Result<Vec<_>>>()
        .map_err(Into::into)
}

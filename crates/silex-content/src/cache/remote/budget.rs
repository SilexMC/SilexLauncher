//! 分类隔离配额与 100%/85% 高低水位滞后淘汰调度逻辑。

use rusqlite::{Connection, params};

use crate::cache::policy::{
    CATEGORY_HASH_MISS, CATEGORY_LOADER_LIST, CATEGORY_PROJECT, CATEGORY_SEARCH, CATEGORY_VERSIONS,
    KNOWN_METADATA_CATEGORIES, low_watermark_bytes, low_watermark_entries, policy_for_category,
};
use crate::cache::remote::candidates::{
    delete_metadata_candidates, fetch_category_candidates, fetch_oldest_image_batch,
    sort_candidates_by_value,
};
use crate::cache::storage::counters::UsageCounters;
use crate::cache::types::EvictionReport;
use crate::error::Result;

/// 元数据淘汰层级（用于总配额收口时的严格优先级排序）。
#[derive(Clone, Copy)]
enum MetadataTier {
    /// 高淘汰优先级分类（`modrinth:search`、`modrinth:hash_miss`）。
    High,
    /// 兜底未知分类（不属于 `KNOWN_METADATA_CATEGORIES` 的所有分类）。
    UnknownFallback,
    /// 中优先级版本列表分类（`modrinth:versions`）。
    Versions,
    /// 低淘汰优先级受保护分类（`modrinth:project`、`loader:list`）。
    Low,
}

/// 元数据总配额收口时的层级遍历顺序（先全部未 pinned，万不得已再动 pinned）。
const METADATA_EVICTION_PASSES: [(MetadataTier, bool); 8] = [
    (MetadataTier::High, false),
    (MetadataTier::UnknownFallback, false),
    (MetadataTier::Versions, false),
    (MetadataTier::Low, false),
    (MetadataTier::High, true),
    (MetadataTier::UnknownFallback, true),
    (MetadataTier::Versions, true),
    (MetadataTier::Low, true),
];

/// 阶段一：逐一检查内存计数器中所有超限分类，并仅在该分类内部淘汰至 `<= 85%` 低水位。
pub(super) fn evict_oversized_categories(
    conn: &mut Connection,
    counters: &mut UsageCounters,
    now: i64,
    report: &mut EvictionReport,
) -> Result<()> {
    let mut oversized: Vec<String> = counters
        .categories
        .iter()
        .filter_map(|(cat, usage)| {
            let policy = policy_for_category(cat);
            if usage.size_bytes > policy.max_bytes || usage.count > policy.max_entries as u64 {
                Some(cat.clone())
            } else {
                None
            }
        })
        .collect();
    oversized.sort();

    for category in oversized {
        let policy = policy_for_category(&category);
        let target_bytes = low_watermark_bytes(policy.max_bytes);
        let target_entries = low_watermark_entries(policy.max_entries);

        for pinned in [false, true] {
            loop {
                let usage = counters.category_usage(&category);
                let below_target =
                    usage.size_bytes <= target_bytes && usage.count <= target_entries;
                let single_compliant = usage.size_bytes <= policy.max_bytes
                    && usage.count <= policy.max_entries as u64
                    && usage.count <= 1;
                if below_target || single_compliant {
                    break;
                }

                let mut batch = fetch_category_candidates(conn, &category, pinned)?;
                if batch.is_empty() {
                    break;
                }
                sort_candidates_by_value(&mut batch, now);

                let mut to_delete = Vec::new();
                let mut cur_bytes = usage.size_bytes;
                let mut cur_count = usage.count;

                for item in batch {
                    let reached_target = cur_bytes <= target_bytes && cur_count <= target_entries;
                    let keep_last_compliant = cur_bytes <= policy.max_bytes
                        && cur_count <= policy.max_entries as u64
                        && cur_count <= 1;
                    if reached_target || keep_last_compliant {
                        break;
                    }
                    cur_bytes = cur_bytes.saturating_sub(item.size_bytes);
                    cur_count = cur_count.saturating_sub(1);
                    to_delete.push(item);
                }

                if to_delete.is_empty() {
                    break;
                }
                delete_metadata_candidates(conn, counters, &to_delete, report)?;
            }
        }
    }
    Ok(())
}

/// 元数据层级淘汰规格参数。
#[derive(Clone, Copy)]
struct MetadataEvictSpec {
    tier: MetadataTier,
    pinned: bool,
    now: i64,
    include_images: bool,
}

/// 阶段二：当元数据总量超过 `max_metadata_bytes` 时，按优先级顺序收口至 `<= 85%`。
pub(super) fn evict_metadata_to_low_watermark(
    conn: &mut Connection,
    counters: &mut UsageCounters,
    max_metadata_bytes: u64,
    now: i64,
    report: &mut EvictionReport,
) -> Result<()> {
    let target_bytes = low_watermark_bytes(max_metadata_bytes);
    for (tier, pinned) in METADATA_EVICTION_PASSES {
        if counters.total_metadata_bytes() <= target_bytes {
            break;
        }
        let spec = MetadataEvictSpec {
            tier,
            pinned,
            now,
            include_images: false,
        };
        evict_metadata_tier_until(conn, counters, spec, report, |bytes, count| {
            bytes <= target_bytes || (bytes <= max_metadata_bytes && count <= 1)
        })?;
    }
    Ok(())
}

/// 阶段三：当图片总量超过 `max_image_bytes` 时，按 LRU 收口至 `<= 85%`。
pub(super) fn evict_images_to_low_watermark(
    conn: &mut Connection,
    counters: &mut UsageCounters,
    max_image_bytes: u64,
    report: &mut EvictionReport,
    files_to_remove: &mut Vec<String>,
) -> Result<()> {
    let target_bytes = low_watermark_bytes(max_image_bytes);
    evict_images_until(
        conn,
        counters,
        report,
        files_to_remove,
        false,
        |bytes, count| bytes <= target_bytes || (bytes <= max_image_bytes && count <= 1),
    )
}

/// 阶段四：当全局总量超过 `max_bytes` 时，按低保护度元数据 -> 图片 -> 高保护度元数据 -> pinned 收口至 `<= 85%`。
pub(super) fn evict_combined_to_low_watermark(
    conn: &mut Connection,
    counters: &mut UsageCounters,
    max_bytes: u64,
    now: i64,
    report: &mut EvictionReport,
    files_to_remove: &mut Vec<String>,
) -> Result<()> {
    let target_bytes = low_watermark_bytes(max_bytes);
    let stop = |bytes: u64, count: u64| bytes <= target_bytes || (bytes <= max_bytes && count <= 1);
    let combined_stopped = |c: &UsageCounters| {
        let total = c.total_metadata_bytes().saturating_add(c.image_bytes);
        let count = c.total_metadata_count().saturating_add(c.image_count);
        stop(total, count)
    };

    for (tier, pinned) in [
        (MetadataTier::High, false),
        (MetadataTier::UnknownFallback, false),
        (MetadataTier::Versions, false),
    ] {
        if combined_stopped(counters) {
            return Ok(());
        }
        let spec = MetadataEvictSpec {
            tier,
            pinned,
            now,
            include_images: true,
        };
        evict_metadata_tier_until(conn, counters, spec, report, stop)?;
    }

    if !combined_stopped(counters) {
        evict_images_until(conn, counters, report, files_to_remove, true, stop)?;
    }

    for (tier, pinned) in [
        (MetadataTier::Low, false),
        (MetadataTier::High, true),
        (MetadataTier::UnknownFallback, true),
        (MetadataTier::Versions, true),
        (MetadataTier::Low, true),
    ] {
        if combined_stopped(counters) {
            return Ok(());
        }
        let spec = MetadataEvictSpec {
            tier,
            pinned,
            now,
            include_images: true,
        };
        evict_metadata_tier_until(conn, counters, spec, report, stop)?;
    }

    Ok(())
}

/// 在指定元数据优先级层级内按价值分升序分批淘汰，直至满足 `should_stop(bytes, count)`。
fn evict_metadata_tier_until<F>(
    conn: &mut Connection,
    counters: &mut UsageCounters,
    spec: MetadataEvictSpec,
    report: &mut EvictionReport,
    should_stop: F,
) -> Result<()>
where
    F: Fn(u64, u64) -> bool,
{
    loop {
        let mut sim_bytes = counters.total_metadata_bytes();
        let mut sim_count = counters.total_metadata_count();
        if spec.include_images {
            sim_bytes = sim_bytes.saturating_add(counters.image_bytes);
            sim_count = sim_count.saturating_add(counters.image_count);
        }
        if should_stop(sim_bytes, sim_count) {
            break;
        }

        let categories = active_categories_for_tier(counters, spec.tier);
        if categories.is_empty() {
            break;
        }

        let mut candidates = Vec::new();
        for cat in &categories {
            candidates.extend(fetch_category_candidates(conn, cat, spec.pinned)?);
        }
        if candidates.is_empty() {
            break;
        }
        sort_candidates_by_value(&mut candidates, spec.now);

        let mut to_delete = Vec::new();
        for item in candidates {
            if should_stop(sim_bytes, sim_count) {
                break;
            }
            sim_bytes = sim_bytes.saturating_sub(item.size_bytes);
            sim_count = sim_count.saturating_sub(1);
            to_delete.push(item);
        }
        if to_delete.is_empty() {
            break;
        }
        delete_metadata_candidates(conn, counters, &to_delete, report)?;
    }
    Ok(())
}

/// 按 LRU 分批淘汰图片记录直至满足 `should_stop(bytes, count)`。
fn evict_images_until<F>(
    conn: &mut Connection,
    counters: &mut UsageCounters,
    report: &mut EvictionReport,
    files_to_remove: &mut Vec<String>,
    include_metadata: bool,
    should_stop: F,
) -> Result<()>
where
    F: Fn(u64, u64) -> bool,
{
    loop {
        let mut sim_bytes = counters.image_bytes;
        let mut sim_count = counters.image_count;
        if include_metadata {
            sim_bytes = sim_bytes.saturating_add(counters.total_metadata_bytes());
            sim_count = sim_count.saturating_add(counters.total_metadata_count());
        }
        if should_stop(sim_bytes, sim_count) {
            break;
        }

        let batch = fetch_oldest_image_batch(conn)?;
        if batch.is_empty() {
            break;
        }

        let mut hashes = Vec::new();
        let mut sizes = Vec::new();
        for (hash, rel_path, size_bytes) in batch {
            if should_stop(sim_bytes, sim_count) {
                break;
            }
            sim_bytes = sim_bytes.saturating_sub(size_bytes);
            sim_count = sim_count.saturating_sub(1);
            hashes.push(hash);
            sizes.push(size_bytes);
            files_to_remove.push(rel_path);
        }
        if hashes.is_empty() {
            break;
        }

        let tx = conn.transaction()?;
        {
            let mut stmt = tx.prepare("DELETE FROM image_cache WHERE url_hash = ?1")?;
            for hash in &hashes {
                stmt.execute(params![hash])?;
            }
        }
        tx.commit()?;

        for size in sizes {
            counters.remove_image(size);
            report.freed_bytes = report.freed_bytes.saturating_add(size);
        }
        report.evicted_images += hashes.len();
    }
    Ok(())
}

/// 返回内存计数器中当前存在且属于目标层级的分类名列表。
fn active_categories_for_tier(counters: &UsageCounters, tier: MetadataTier) -> Vec<String> {
    let mut cats: Vec<String> = counters
        .categories
        .keys()
        .filter(|cat| match tier {
            MetadataTier::High => matches!(cat.as_str(), CATEGORY_SEARCH | CATEGORY_HASH_MISS),
            MetadataTier::UnknownFallback => !KNOWN_METADATA_CATEGORIES.contains(&cat.as_str()),
            MetadataTier::Versions => cat.as_str() == CATEGORY_VERSIONS,
            MetadataTier::Low => matches!(cat.as_str(), CATEGORY_PROJECT | CATEGORY_LOADER_LIST),
        })
        .cloned()
        .collect();
    cats.sort();
    cats
}

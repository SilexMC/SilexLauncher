//! 远程缓存治理引擎：分类隔离高低水位淘汰、价值感知保活（Pinning）与物理空间回收。

use std::collections::HashSet;
use std::fs;
use std::io;

use rusqlite::params;
use tracing::warn;

use crate::cache::policy::CATEGORY_PROJECT;
use crate::cache::remote::RemoteCache;
use crate::cache::remote::budget::{
    evict_combined_to_low_watermark, evict_images_to_low_watermark,
    evict_metadata_to_low_watermark, evict_oversized_categories,
};
use crate::cache::storage::schema::incremental_vacuum_bounded;
use crate::cache::types::EvictionReport;
use crate::error::Result;
use crate::unix_timestamp_secs;

impl RemoteCache {
    /// 按分类隔离配额、元数据/图片分项配额与全局总配额执行 100% 高水位触发 / 85% 低水位收口淘汰。
    ///
    /// 淘汰顺序严格遵循：
    /// 1. 任意超限元数据分类先在自身内部收口至 `<= 85%`，绝不误杀其他分类；
    /// 2. 元数据总量超 `max_metadata_bytes` 时按分类淘汰优先级收口至 `<= 85%`（pinned 最后动）；
    /// 3. 图片总量超 `max_image_bytes` 时按 LRU 收口至 `<= 85%`；
    /// 4. 全局总量超 `max_bytes` 时按低保护度元数据 -> 图片 -> 高保护度元数据 -> pinned 收口至 `<= 85%`。
    ///
    /// 淘汰发生后执行有界增量空间回收（单次最多 2,048 页）并同步删除已淘汰图片的磁盘文件。
    pub fn evict_to_budget(&self) -> Result<EvictionReport> {
        let _ = self.flush_pending_touches()?;
        let max_bytes = self.max_bytes();
        let max_metadata_bytes = self.max_metadata_bytes();
        let max_image_bytes = self.max_image_bytes();
        let now = unix_timestamp_secs();

        let (report, files_to_remove) = {
            let mut conn = self.lock_write_conn()?;
            let mut counters = self.lock_counters()?;
            if !counters.needs_eviction(max_metadata_bytes, max_image_bytes, max_bytes) {
                return Ok(EvictionReport::default());
            }

            let mut report = EvictionReport::default();
            let mut files_to_remove = Vec::new();

            // 1. 分类隔离配额收口（仅在超限分类内部淘汰至 <= 85%）
            evict_oversized_categories(&mut conn, &mut counters, now, &mut report)?;

            // 2. 元数据总配额收口（按分类淘汰优先级至 <= 85%）
            if counters.total_metadata_bytes() > max_metadata_bytes {
                evict_metadata_to_low_watermark(
                    &mut conn,
                    &mut counters,
                    max_metadata_bytes,
                    now,
                    &mut report,
                )?;
            }

            // 3. 图片总配额收口（按 LRU 至 <= 85%）
            if counters.image_bytes > max_image_bytes {
                evict_images_to_low_watermark(
                    &mut conn,
                    &mut counters,
                    max_image_bytes,
                    &mut report,
                    &mut files_to_remove,
                )?;
            }

            // 4. 全局总配额收口（按优先级至 <= 85%）
            if counters
                .total_metadata_bytes()
                .saturating_add(counters.image_bytes)
                > max_bytes
            {
                evict_combined_to_low_watermark(
                    &mut conn,
                    &mut counters,
                    max_bytes,
                    now,
                    &mut report,
                    &mut files_to_remove,
                )?;
            }

            if report.evicted_metadata > 0 || report.evicted_images > 0 {
                incremental_vacuum_bounded(&conn)?;
            }
            (report, files_to_remove)
        };

        for rel in files_to_remove {
            let abs = self.images_dir().join(&rel);
            match fs::remove_file(&abs) {
                Ok(()) => {}
                Err(err) if err.kind() == io::ErrorKind::NotFound => {}
                Err(err) => {
                    warn!(
                        path = %abs.display(),
                        error = %err,
                        "failed to remove evicted cached image file"
                    );
                }
            }
        }

        Ok(report)
    }

    /// 在单个事务中同步指定分类下的保活（Pinning）缓存键集合：
    /// 将 `keys` 中命中的记录设为 `pinned = 1`，其余同分类记录重置为 `pinned = 0`，
    /// 返回当前实际处于 `pinned = 1` 状态的条目数量。
    pub(crate) fn sync_pinned_metadata_keys(
        &self,
        category: &str,
        keys: &[String],
    ) -> Result<usize> {
        let unique_keys: HashSet<&str> = keys
            .iter()
            .map(|k| k.as_str())
            .filter(|k| !k.is_empty())
            .collect();

        let mut conn = self.lock_write_conn()?;
        let tx = conn.transaction()?;
        tx.execute(
            "UPDATE metadata_cache SET pinned = 0 WHERE category = ?1 AND pinned != 0",
            params![category],
        )?;

        if !unique_keys.is_empty() {
            let mut stmt = tx.prepare(
                "UPDATE metadata_cache SET pinned = 1 WHERE category = ?1 AND cache_key = ?2",
            )?;
            for key in unique_keys {
                stmt.execute(params![category, key])?;
            }
        }

        let pinned_count: i64 = tx.query_row(
            "SELECT COUNT(*) FROM metadata_cache WHERE category = ?1 AND pinned = 1",
            params![category],
            |row| row.get(0),
        )?;
        tx.commit()?;
        Ok(pinned_count.max(0) as usize)
    }

    /// 同步本地已安装 Modrinth 项目的保活集合（将 `project_ids` 映射为 `modrinth:project:<id>`）。
    pub fn sync_pinned_projects(&self, project_ids: &[String]) -> Result<usize> {
        let keys: Vec<String> = project_ids
            .iter()
            .map(|id| id.trim())
            .filter(|id| !id.is_empty())
            .map(|id| format!("{CATEGORY_PROJECT}:{id}"))
            .collect();
        self.sync_pinned_metadata_keys(CATEGORY_PROJECT, &keys)
    }
}

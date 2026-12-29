//! 远程缓存内存实时分类字节计数器，避免每次写入执行全表 `SUM(size_bytes)`。

use std::collections::HashMap;

use rusqlite::Connection;

use crate::cache::policy::policy_for_category;
use crate::error::Result;

/// 单个元数据分类的内存实时占用统计。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct CategoryUsage {
    /// 当前分类的条目数量。
    pub count: u64,
    /// 当前分类的实际落盘字节数（压缩后 `size_bytes` 之和）。
    pub size_bytes: u64,
    /// 当前分类的原始未压缩字节数（`raw_size_bytes` 之和）。
    pub raw_size_bytes: u64,
}

/// 远程缓存的内存实时占用计数器（元数据按分类统计 + 图片总计）。
#[derive(Debug, Clone, Default)]
pub(crate) struct UsageCounters {
    /// 各元数据分类的 `(count, size_bytes, raw_size_bytes)`。
    pub categories: HashMap<String, CategoryUsage>,
    /// 图片缓存总条目数。
    pub image_count: u64,
    /// 图片缓存总字节数。
    pub image_bytes: u64,
}

impl UsageCounters {
    /// 打开数据库时一次性分组聚合初始化内存计数器。
    pub(crate) fn load_from_db(conn: &Connection) -> Result<Self> {
        let mut counters = Self::default();
        counters.reload_from_db(conn)?;
        Ok(counters)
    }

    /// 从数据库重新同步全量计数器（用于过期批量清理等低频维护操作）。
    pub(crate) fn reload_from_db(&mut self, conn: &Connection) -> Result<()> {
        self.categories.clear();

        let mut stmt = conn.prepare(
            r#"
            SELECT category, COUNT(*), COALESCE(SUM(size_bytes), 0), COALESCE(SUM(raw_size_bytes), 0)
            FROM metadata_cache
            GROUP BY category
            "#,
        )?;
        let rows = stmt.query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, i64>(1)?.max(0) as u64,
                row.get::<_, i64>(2)?.max(0) as u64,
                row.get::<_, i64>(3)?.max(0) as u64,
            ))
        })?;
        for row in rows {
            let (category, count, size_bytes, raw_size_bytes) = row?;
            if count > 0 {
                self.categories.insert(
                    category,
                    CategoryUsage {
                        count,
                        size_bytes,
                        raw_size_bytes,
                    },
                );
            }
        }

        let (img_count, img_bytes): (i64, i64) = conn.query_row(
            "SELECT COUNT(*), COALESCE(SUM(size_bytes), 0) FROM image_cache",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )?;
        self.image_count = img_count.max(0) as u64;
        self.image_bytes = img_bytes.max(0) as u64;
        Ok(())
    }

    /// 清空全部内存计数。
    pub(crate) fn clear(&mut self) {
        self.categories.clear();
        self.image_count = 0;
        self.image_bytes = 0;
    }

    /// 增量记录一条新写入的元数据条目。
    pub(crate) fn add_metadata(&mut self, category: &str, size_bytes: u64, raw_size_bytes: u64) {
        let entry = self.categories.entry(category.to_owned()).or_default();
        entry.count = entry.count.saturating_add(1);
        entry.size_bytes = entry.size_bytes.saturating_add(size_bytes);
        entry.raw_size_bytes = entry.raw_size_bytes.saturating_add(raw_size_bytes);
    }

    /// 增量扣减一条被删除或覆盖的元数据条目。
    pub(crate) fn remove_metadata(&mut self, category: &str, size_bytes: u64, raw_size_bytes: u64) {
        let should_remove = if let Some(entry) = self.categories.get_mut(category) {
            entry.count = entry.count.saturating_sub(1);
            entry.size_bytes = entry.size_bytes.saturating_sub(size_bytes);
            entry.raw_size_bytes = entry.raw_size_bytes.saturating_sub(raw_size_bytes);
            entry.count == 0
        } else {
            false
        };
        if should_remove {
            self.categories.remove(category);
        }
    }

    /// 增量记录或更新一条图片缓存记录（`old_size` 为同 `url_hash` 旧记录的字节数）。
    pub(crate) fn upsert_image(&mut self, old_size: Option<u64>, new_size: u64) {
        match old_size {
            Some(prev) => {
                self.image_bytes = self
                    .image_bytes
                    .saturating_sub(prev)
                    .saturating_add(new_size);
            }
            None => {
                self.image_count = self.image_count.saturating_add(1);
                self.image_bytes = self.image_bytes.saturating_add(new_size);
            }
        }
    }

    /// 增量扣减一条被删除的图片缓存记录。
    pub(crate) fn remove_image(&mut self, size_bytes: u64) {
        self.image_count = self.image_count.saturating_sub(1);
        self.image_bytes = self.image_bytes.saturating_sub(size_bytes);
    }

    /// 返回元数据总条目数。
    pub(crate) fn total_metadata_count(&self) -> u64 {
        self.categories
            .values()
            .fold(0u64, |acc, usage| acc.saturating_add(usage.count))
    }

    /// 返回元数据总落盘字节数（压缩后）。
    pub(crate) fn total_metadata_bytes(&self) -> u64 {
        self.categories
            .values()
            .fold(0u64, |acc, usage| acc.saturating_add(usage.size_bytes))
    }

    /// 返回元数据总原始未压缩字节数。
    pub(crate) fn total_metadata_raw_bytes(&self) -> u64 {
        self.categories
            .values()
            .fold(0u64, |acc, usage| acc.saturating_add(usage.raw_size_bytes))
    }

    /// 返回指定分类的当前占用（不存在时返回全零）。
    pub(crate) fn category_usage(&self, category: &str) -> CategoryUsage {
        self.categories.get(category).copied().unwrap_or_default()
    }

    /// O(分类数) 判断当前是否触发任一高水位（100%）淘汰条件。
    pub(crate) fn needs_eviction(
        &self,
        max_metadata_bytes: u64,
        max_image_bytes: u64,
        max_bytes: u64,
    ) -> bool {
        let mut total_meta_bytes = 0u64;
        for (category, usage) in &self.categories {
            let policy = policy_for_category(category);
            if usage.size_bytes > policy.max_bytes || usage.count > policy.max_entries as u64 {
                return true;
            }
            total_meta_bytes = total_meta_bytes.saturating_add(usage.size_bytes);
        }

        total_meta_bytes > max_metadata_bytes
            || self.image_bytes > max_image_bytes
            || total_meta_bytes.saturating_add(self.image_bytes) > max_bytes
    }
}

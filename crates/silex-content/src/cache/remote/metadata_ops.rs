//! [`RemoteCache`] 元数据 SWR 查询、轻量预检、准入控制批量写入与短时负缓存操作。

use std::time::Duration;

use rusqlite::{OptionalExtension as _, params};
use tracing::warn;

use crate::cache::policy::{
    CATEGORY_HASH_MISS, MAX_SINGLE_METADATA_ENTRY_BYTES, SOFT_TTL_HASH_MISS,
};
use crate::cache::remote::RemoteCache;
use crate::cache::storage::codec::encode_payload;
use crate::cache::storage::schema::row_to_metadata_entry;
use crate::cache::types::{CacheLookup, MetadataEntry, MetadataMeta, MetadataWriteItem, is_fresh};
use crate::error::Result;
use crate::unix_timestamp_secs;

/// 事务提交后应用到内存计数器的增量变更项。
enum CounterDelta {
    /// 新增一条元数据记录 `(category, size_bytes, raw_size_bytes)`。
    Add(String, u64, u64),
    /// 移除一条元数据记录 `(category, size_bytes, raw_size_bytes)`。
    Remove(String, u64, u64),
}

impl RemoteCache {
    /// 按键查询元数据缓存并依据 `soft_ttl` 判断 `Fresh` / `Stale` / `Miss`（纯只读路径）。
    ///
    /// 命中时将访问时间戳与 `hit_count` 增量记录到内存待刷队列，绝不阻塞于写锁；
    /// 若底层载荷解码或解压损坏，会先释放只读连接锁再通过写连接删除损坏行、扣减内存计数并返回
    /// [`CacheLookup::Miss`] 以实现读路径自愈。
    pub fn get_metadata(
        &self,
        key: &str,
        soft_ttl: Duration,
    ) -> Result<CacheLookup<MetadataEntry>> {
        let row_result = {
            let conn = self.lock_read_conn()?;
            conn.query_row(
                r#"
                SELECT cache_key, category, payload, etag, last_modified,
                       fetched_at, last_accessed_at, size_bytes, encoding, raw_size_bytes
                FROM metadata_cache
                WHERE cache_key = ?1
                "#,
                params![key],
                row_to_metadata_entry,
            )
            .optional()?
        };

        let mut entry = match row_result {
            None => return Ok(CacheLookup::Miss),
            Some(Err(reason)) => {
                warn!(
                    cache_key = key,
                    reason, "corrupted metadata cache payload; deleting row and returning miss"
                );
                {
                    let conn = self.lock_write_conn()?;
                    let old_meta: Option<(String, u64, u64)> = conn
                        .query_row(
                            "SELECT category, size_bytes, raw_size_bytes FROM metadata_cache WHERE cache_key = ?1",
                            params![key],
                            |row| {
                                Ok((
                                    row.get(0)?,
                                    row.get::<_, i64>(1)?.max(0) as u64,
                                    row.get::<_, i64>(2)?.max(0) as u64,
                                ))
                            },
                        )
                        .optional()?;
                    let deleted = conn
                        .execute(
                            "DELETE FROM metadata_cache WHERE cache_key = ?1",
                            params![key],
                        )
                        .unwrap_or(0);
                    if deleted > 0
                        && let Some((category, size_bytes, raw_size_bytes)) = old_meta
                    {
                        let mut counters = self.lock_counters()?;
                        counters.remove_metadata(&category, size_bytes, raw_size_bytes);
                    }
                }
                if let Ok(mut touches) = self.lock_pending_touches() {
                    touches.remove_metadata(key);
                }
                return Ok(CacheLookup::Miss);
            }
            Some(Ok(entry)) => entry,
        };

        let now = unix_timestamp_secs();
        {
            let mut touches = self.lock_pending_touches()?;
            touches.record_metadata(key, now);
        }
        entry.last_accessed_at = now;

        if is_fresh(entry.fetched_at, now, soft_ttl) {
            Ok(CacheLookup::Fresh(entry))
        } else {
            Ok(CacheLookup::Stale(entry))
        }
    }

    /// 轻量预检元数据缓存的新鲜度与条件请求验证器（`ETag` / `Last-Modified`）。
    ///
    /// 该方法仅在只读连接上查询 `fetched_at, etag, last_modified` 三列，绝不读取或解压 `payload`，
    /// 也不写回 `last_accessed_at`。
    pub fn peek_metadata_meta(
        &self,
        key: &str,
        soft_ttl: Duration,
    ) -> Result<CacheLookup<MetadataMeta>> {
        let conn = self.lock_read_conn()?;
        let meta = conn
            .query_row(
                "SELECT fetched_at, etag, last_modified FROM metadata_cache WHERE cache_key = ?1",
                params![key],
                |row| {
                    Ok(MetadataMeta {
                        fetched_at: row.get(0)?,
                        etag: row.get(1)?,
                        last_modified: row.get(2)?,
                    })
                },
            )
            .optional()?;

        let Some(meta) = meta else {
            return Ok(CacheLookup::Miss);
        };

        let now = unix_timestamp_secs();
        if is_fresh(meta.fetched_at, now, soft_ttl) {
            Ok(CacheLookup::Fresh(meta))
        } else {
            Ok(CacheLookup::Stale(meta))
        }
    }

    /// 写入或更新单条元数据缓存条目，执行单条 2 MiB 准入控制并在触发高水位时自动滞后淘汰。
    pub fn put_metadata(
        &self,
        key: &str,
        category: &str,
        payload: &str,
        etag: Option<&str>,
        last_modified: Option<&str>,
    ) -> Result<()> {
        self.put_metadata_batch(&[MetadataWriteItem {
            key,
            category,
            payload,
            etag,
            last_modified,
        }])
    }

    /// 在单个 SQLite 事务中批量写入元数据缓存条目（走自适应 Raw Deflate 压缩编码）：
    /// - 若单条压缩后落盘体积超过 [`MAX_SINGLE_METADATA_ENTRY_BYTES`]（2 MiB），跳过入库并删除同键旧记录；
    /// - 事务提交后同步更新内存分类计数器，并 O(分类数) 判断是否需要触发高低水位滞后淘汰。
    pub fn put_metadata_batch(&self, items: &[MetadataWriteItem<'_>]) -> Result<()> {
        if items.is_empty() {
            return Ok(());
        }

        // 在获取数据库互斥锁前完成压缩编码，降低锁持有时间，并顺手刷入内存积攒的访问热度。
        let encoded_items: Vec<_> = items.iter().map(|it| encode_payload(it.payload)).collect();
        let _ = self.flush_pending_touches()?;
        let now = unix_timestamp_secs();

        let should_evict = {
            let mut conn = self.lock_write_conn()?;
            let tx = conn.transaction()?;
            let mut deltas = Vec::with_capacity(items.len() * 2);

            {
                let mut select_old = tx.prepare(
                    "SELECT category, size_bytes, raw_size_bytes FROM metadata_cache WHERE cache_key = ?1",
                )?;
                let mut delete_old =
                    tx.prepare("DELETE FROM metadata_cache WHERE cache_key = ?1")?;
                let mut upsert_stmt = tx.prepare(
                    r#"
                    INSERT INTO metadata_cache (
                        cache_key, category, payload, etag, last_modified,
                        fetched_at, last_accessed_at, size_bytes, encoding, raw_size_bytes
                    ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)
                    ON CONFLICT(cache_key) DO UPDATE SET
                        category = excluded.category,
                        payload = excluded.payload,
                        etag = excluded.etag,
                        last_modified = excluded.last_modified,
                        fetched_at = excluded.fetched_at,
                        last_accessed_at = excluded.last_accessed_at,
                        size_bytes = excluded.size_bytes,
                        encoding = excluded.encoding,
                        raw_size_bytes = excluded.raw_size_bytes
                    "#,
                )?;

                for (item, encoded) in items.iter().zip(encoded_items.iter()) {
                    let old_row: Option<(String, u64, u64)> = select_old
                        .query_row(params![item.key], |row| {
                            Ok((
                                row.get(0)?,
                                row.get::<_, i64>(1)?.max(0) as u64,
                                row.get::<_, i64>(2)?.max(0) as u64,
                            ))
                        })
                        .optional()?;

                    let stored_bytes = encoded.stored_size_bytes() as u64;
                    if stored_bytes > MAX_SINGLE_METADATA_ENTRY_BYTES {
                        warn!(
                            cache_key = item.key,
                            category = item.category,
                            stored_bytes,
                            max_bytes = MAX_SINGLE_METADATA_ENTRY_BYTES,
                            "skipping oversized metadata cache entry and deleting any stale record"
                        );
                        if let Some((old_cat, old_size, old_raw)) = old_row {
                            delete_old.execute(params![item.key])?;
                            deltas.push(CounterDelta::Remove(old_cat, old_size, old_raw));
                        }
                        continue;
                    }

                    if let Some((old_cat, old_size, old_raw)) = old_row {
                        deltas.push(CounterDelta::Remove(old_cat, old_size, old_raw));
                    }

                    let raw_bytes = item.payload.len() as u64;
                    upsert_stmt.execute(params![
                        item.key,
                        item.category,
                        encoded.as_sql_value(),
                        item.etag,
                        item.last_modified,
                        now,
                        now,
                        stored_bytes as i64,
                        encoded.encoding(),
                        raw_bytes as i64,
                    ])?;
                    deltas.push(CounterDelta::Add(
                        item.category.to_owned(),
                        stored_bytes,
                        raw_bytes,
                    ));
                }
            }

            tx.commit()?;

            let mut counters = self.lock_counters()?;
            for delta in deltas {
                match delta {
                    CounterDelta::Add(cat, size, raw) => counters.add_metadata(&cat, size, raw),
                    CounterDelta::Remove(cat, size, raw) => {
                        counters.remove_metadata(&cat, size, raw)
                    }
                }
            }
            counters.needs_eviction(
                self.max_metadata_bytes(),
                self.max_image_bytes(),
                self.max_bytes(),
            )
        };

        if should_evict {
            let _ = self.evict_to_budget()?;
        }
        Ok(())
    }

    /// 构造 Modrinth 哈希反查短时负缓存主键。
    pub(crate) fn hash_miss_cache_key(algorithm: &str, hash: &str) -> String {
        format!(
            "{CATEGORY_HASH_MISS}:{}:{}",
            algorithm.trim().to_ascii_lowercase(),
            hash.trim().to_ascii_lowercase()
        )
    }

    /// 写入单条哈希反查未命中（404）短时负缓存记录。
    #[cfg(test)]
    pub(crate) fn put_hash_miss(&self, algorithm: &str, hash: &str) -> Result<()> {
        let key = Self::hash_miss_cache_key(algorithm, hash);
        self.put_metadata(&key, CATEGORY_HASH_MISS, "{}", None, None)
    }

    /// 单事务批量写入多条哈希反查未命中（404）短时负缓存记录。
    pub fn put_hash_misses_batch(&self, algorithm: &str, hashes: &[String]) -> Result<()> {
        if hashes.is_empty() {
            return Ok(());
        }
        let keys: Vec<String> = hashes
            .iter()
            .map(|hash| Self::hash_miss_cache_key(algorithm, hash))
            .collect();
        let items: Vec<MetadataWriteItem<'_>> = keys
            .iter()
            .map(|key| MetadataWriteItem {
                key: key.as_str(),
                category: CATEGORY_HASH_MISS,
                payload: "{}",
                etag: None,
                last_modified: None,
            })
            .collect();
        self.put_metadata_batch(&items)
    }

    /// 检查指定摘要是否处于有效的短时负缓存窗口（默认软过期 [`SOFT_TTL_HASH_MISS`] = 6 小时）。
    pub fn is_hash_miss(&self, algorithm: &str, hash: &str) -> Result<bool> {
        let key = Self::hash_miss_cache_key(algorithm, hash);
        Ok(self
            .peek_metadata_meta(&key, SOFT_TTL_HASH_MISS)?
            .is_fresh())
    }

    /// 在收到 HTTP `304 Not Modified` 后刷新元数据条目的 `fetched_at` 与 `last_accessed_at`。
    ///
    /// 若提供了新的 `etag` 或 `last_modified`，会同步更新；否则保留原值。
    pub fn touch_metadata_revalidated(
        &self,
        key: &str,
        etag: Option<&str>,
        last_modified: Option<&str>,
    ) -> Result<()> {
        let now = unix_timestamp_secs();
        let conn = self.lock_write_conn()?;
        conn.execute(
            r#"
            UPDATE metadata_cache
            SET fetched_at = ?2,
                last_accessed_at = ?2,
                etag = COALESCE(?3, etag),
                last_modified = COALESCE(?4, last_modified)
            WHERE cache_key = ?1
            "#,
            params![key, now, etag, last_modified],
        )?;
        Ok(())
    }
}

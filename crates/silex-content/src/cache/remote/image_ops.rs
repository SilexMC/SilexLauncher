//! [`RemoteCache`] 的 `image_cache` 索引表 CRUD 操作（纯元数据索引，不含图片二进制 BLOB）。

use rusqlite::{OptionalExtension as _, params};

use crate::cache::remote::RemoteCache;
use crate::cache::storage::schema::row_to_image_record;
use crate::cache::types::ImageCacheRecord;
use crate::error::Result;
use crate::{normalize_slashes, unix_timestamp_secs};

impl RemoteCache {
    /// 按 `url_hash` 查询 `image_cache` 表中的图片记录（走只读连接）。
    pub(crate) fn get_image_record(&self, url_hash: &str) -> Result<Option<ImageCacheRecord>> {
        let conn = self.lock_read_conn()?;
        let record = conn
            .query_row(
                r#"
                SELECT url_hash, source_url, rel_path, width, height,
                       size_bytes, etag, fetched_at, last_accessed_at, light_backdrop
                FROM image_cache
                WHERE url_hash = ?1
                "#,
                params![url_hash],
                row_to_image_record,
            )
            .optional()?;
        Ok(record)
    }

    /// 在内存中记录图片缓存访问热度（1 小时节流合并，不直接写盘，不获取写连接锁）。
    pub(crate) fn touch_image_accessed(&self, url_hash: &str, now: i64) -> Result<()> {
        let mut touches = self.lock_pending_touches()?;
        touches.record_image(url_hash, now);
        Ok(())
    }

    /// 在收到 HTTP `304 Not Modified` 后于写连接刷新图片缓存记录的 `fetched_at`、`last_accessed_at` 与可选 `etag`。
    pub(crate) fn touch_image_revalidated(&self, url_hash: &str, etag: Option<&str>) -> Result<()> {
        let now = unix_timestamp_secs();
        let conn = self.lock_write_conn()?;
        conn.execute(
            r#"
            UPDATE image_cache
            SET fetched_at = ?2,
                last_accessed_at = ?2,
                etag = COALESCE(?3, etag)
            WHERE url_hash = ?1
            "#,
            params![url_hash, now, etag],
        )?;
        Ok(())
    }

    /// 回写指定图片缓存记录的 `light_backdrop` 判定结果（走写连接）。
    pub(crate) fn update_image_light_backdrop(
        &self,
        url_hash: &str,
        light_backdrop: bool,
    ) -> Result<()> {
        let conn = self.lock_write_conn()?;
        conn.execute(
            "UPDATE image_cache SET light_backdrop = ?2 WHERE url_hash = ?1",
            params![url_hash, i64::from(light_backdrop)],
        )?;
        Ok(())
    }

    /// 写入或更新 `image_cache` 元数据记录，并通过内存计数器判断是否触发高低水位淘汰。
    pub(crate) fn upsert_image_record(&self, record: &ImageCacheRecord) -> Result<()> {
        let should_evict = {
            let conn = self.lock_write_conn()?;
            let old_size: Option<u64> = conn
                .query_row(
                    "SELECT size_bytes FROM image_cache WHERE url_hash = ?1",
                    params![record.url_hash],
                    |row| Ok(row.get::<_, i64>(0)?.max(0) as u64),
                )
                .optional()?;

            conn.execute(
                r#"
                INSERT INTO image_cache (
                    url_hash, source_url, rel_path, width, height,
                    size_bytes, etag, fetched_at, last_accessed_at, light_backdrop
                ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)
                ON CONFLICT(url_hash) DO UPDATE SET
                    source_url = excluded.source_url,
                    rel_path = excluded.rel_path,
                    width = excluded.width,
                    height = excluded.height,
                    size_bytes = excluded.size_bytes,
                    etag = excluded.etag,
                    fetched_at = excluded.fetched_at,
                    last_accessed_at = excluded.last_accessed_at,
                    light_backdrop = excluded.light_backdrop
                "#,
                params![
                    record.url_hash,
                    record.source_url,
                    normalize_slashes(&record.rel_path),
                    record.width as i64,
                    record.height as i64,
                    record.size_bytes as i64,
                    record.etag,
                    record.fetched_at,
                    record.last_accessed_at,
                    record.light_backdrop.map(i64::from),
                ],
            )?;

            let mut counters = self.lock_counters()?;
            counters.upsert_image(old_size, record.size_bytes);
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

    /// 删除指定 `url_hash` 的 `image_cache` 记录（用于磁盘文件丢失后的自愈）。
    pub(crate) fn delete_image_record(&self, url_hash: &str) -> Result<bool> {
        let affected = {
            let conn = self.lock_write_conn()?;
            let old_size: Option<u64> = conn
                .query_row(
                    "SELECT size_bytes FROM image_cache WHERE url_hash = ?1",
                    params![url_hash],
                    |row| Ok(row.get::<_, i64>(0)?.max(0) as u64),
                )
                .optional()?;

            let affected = conn.execute(
                "DELETE FROM image_cache WHERE url_hash = ?1",
                params![url_hash],
            )?;
            if affected > 0
                && let Some(size) = old_size
            {
                let mut counters = self.lock_counters()?;
                counters.remove_image(size);
            }
            affected
        };

        if affected > 0 {
            let mut touches = self.lock_pending_touches()?;
            touches.remove_image(url_hash);
        }
        Ok(affected > 0)
    }
}

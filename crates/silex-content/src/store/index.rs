//! 基于嵌入式 SQLite（`rusqlite` bundled）的全局资源索引库（`resources/index.db`）。

mod refs;
mod schema;
mod snapshots;

use std::fs;
use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use rusqlite::{Connection, OptionalExtension as _, params};
use silex_core::config::StorageLayout;

use crate::error::{ContentError, Result};
#[cfg(test)]
pub(crate) use crate::store::index::schema::SCHEMA_VERSION;
use crate::store::index::schema::{row_to_blob, run_migrations};
use crate::store::model::{BlobSearchQuery, IndexedBlob, ResourceKind};
use crate::unix_timestamp_secs;

/// SQLite 并发写锁等待超时（毫秒）。
const BUSY_TIMEOUT_MS: u64 = 5_000;

/// 线程安全的全局资源 SQLite 索引句柄。
#[derive(Debug, Clone)]
pub struct ResourceIndex {
    conn: Arc<Mutex<Connection>>,
}

impl ResourceIndex {
    /// 打开或创建指定路径的 SQLite 索引库并自动执行版本化 Schema 迁移。
    pub(crate) fn open(db_path: &Path) -> Result<Self> {
        if let Some(parent) = db_path.parent() {
            fs::create_dir_all(parent).map_err(|source| ContentError::Io {
                path: parent.to_path_buf(),
                source,
            })?;
        }
        let conn = Connection::open(db_path)?;
        Self::initialize_connection(conn, true)
    }

    /// 基于方案 A [`StorageLayout`] 打开 `resources/index.db`。
    pub(crate) fn from_layout(layout: &StorageLayout) -> Result<Self> {
        Self::open(&layout.resources_index_db())
    }

    /// 打开内存模式 SQLite 索引库（用于自动化单元测试）。
    #[cfg(test)]
    pub(crate) fn open_in_memory() -> Result<Self> {
        let conn = Connection::open_in_memory()?;
        Self::initialize_connection(conn, false)
    }

    /// 查询当前数据库记录的 `PRAGMA user_version` 版本号。
    #[cfg(test)]
    pub(crate) fn schema_version(&self) -> Result<u32> {
        let conn = self.lock_conn()?;
        let version: u32 = conn.query_row("PRAGMA user_version", [], |row| row.get(0))?;
        Ok(version)
    }

    /// 幂等写入或更新全局 blob 记录（保留已有非空 Modrinth 缓存字段）。
    pub(crate) fn upsert_blob(&self, record: &IndexedBlob) -> Result<()> {
        let conn = self.lock_conn()?;
        let now = unix_timestamp_secs();
        let created_at = if record.created_at > 0 {
            record.created_at
        } else {
            now
        };
        let updated_at = if record.updated_at > 0 {
            record.updated_at
        } else {
            now
        };
        let authors_json =
            serde_json::to_string(&record.metadata.authors).unwrap_or_else(|_| "[]".to_owned());

        conn.execute(
            r#"
            INSERT INTO blobs (
                sha256, sha1, sha512, size, kind, display_name, mod_id, version,
                description, authors_json, loader, icon_path, pack_format,
                modrinth_project_id, modrinth_version_id, created_at, updated_at
            ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17)
            ON CONFLICT(sha256) DO UPDATE SET
                sha1 = excluded.sha1,
                sha512 = excluded.sha512,
                size = excluded.size,
                kind = excluded.kind,
                display_name = excluded.display_name,
                mod_id = excluded.mod_id,
                version = excluded.version,
                description = excluded.description,
                authors_json = excluded.authors_json,
                loader = excluded.loader,
                icon_path = excluded.icon_path,
                pack_format = excluded.pack_format,
                modrinth_project_id = COALESCE(excluded.modrinth_project_id, blobs.modrinth_project_id),
                modrinth_version_id = COALESCE(excluded.modrinth_version_id, blobs.modrinth_version_id),
                updated_at = excluded.updated_at
            "#,
            params![
                record.hashes.sha256.to_ascii_lowercase(),
                record.hashes.sha1.to_ascii_lowercase(),
                record.hashes.sha512.to_ascii_lowercase(),
                record.hashes.size as i64,
                record.metadata.kind.as_str(),
                record.metadata.name,
                record.metadata.id,
                record.metadata.version,
                record.metadata.description,
                authors_json,
                record.metadata.loader,
                record.metadata.icon_path,
                record.metadata.pack_format,
                record.modrinth_project_id,
                record.modrinth_version_id,
                created_at,
                updated_at,
            ],
        )?;
        Ok(())
    }

    /// 更新指定 blob 的 Modrinth 项目与版本映射缓存。
    pub fn update_modrinth_cache(
        &self,
        sha256: &str,
        project_id: Option<&str>,
        version_id: Option<&str>,
    ) -> Result<bool> {
        let conn = self.lock_conn()?;
        let affected = conn.execute(
            r#"
            UPDATE blobs
            SET modrinth_project_id = ?2,
                modrinth_version_id = ?3,
                updated_at = ?4
            WHERE sha256 = ?1
            "#,
            params![
                sha256.trim().to_ascii_lowercase(),
                project_id,
                version_id,
                unix_timestamp_secs(),
            ],
        )?;
        Ok(affected > 0)
    }

    /// 按 SHA-256 精确查询全局 blob 记录。
    pub(crate) fn get_blob_by_sha256(&self, sha256: &str) -> Result<Option<IndexedBlob>> {
        let conn = self.lock_conn()?;
        let mut stmt = conn.prepare(
            r#"
            SELECT sha256, sha1, sha512, size, kind, display_name, mod_id, version,
                   description, authors_json, loader, icon_path, pack_format,
                   modrinth_project_id, modrinth_version_id, created_at, updated_at
            FROM blobs
            WHERE sha256 = ?1
            "#,
        )?;
        let record = stmt
            .query_row(params![sha256.trim().to_ascii_lowercase()], row_to_blob)
            .optional()?;
        Ok(record)
    }

    /// 按 SHA-512 精确查询全局 blob 记录（供 Modrinth 批量反查使用）。
    pub(crate) fn get_blob_by_sha512(&self, sha512: &str) -> Result<Option<IndexedBlob>> {
        let conn = self.lock_conn()?;
        let mut stmt = conn.prepare(
            r#"
            SELECT sha256, sha1, sha512, size, kind, display_name, mod_id, version,
                   description, authors_json, loader, icon_path, pack_format,
                   modrinth_project_id, modrinth_version_id, created_at, updated_at
            FROM blobs
            WHERE sha512 = ?1
            "#,
        )?;
        let record = stmt
            .query_row(params![sha512.trim().to_ascii_lowercase()], row_to_blob)
            .optional()?;
        Ok(record)
    }

    /// 按类型与关键词检索全局资源库。
    pub(crate) fn search_blobs(&self, query: &BlobSearchQuery) -> Result<Vec<IndexedBlob>> {
        let conn = self.lock_conn()?;
        let kind_filter = query.kind.map(ResourceKind::as_str);
        let like_pattern = query
            .keyword
            .as_deref()
            .map(str::trim)
            .filter(|kw| !kw.is_empty())
            .map(|kw| format!("%{}%", kw.to_ascii_lowercase()));
        let limit = query.limit.map(|n| n as i64).unwrap_or(-1);

        let mut stmt = conn.prepare(
            r#"
            SELECT sha256, sha1, sha512, size, kind, display_name, mod_id, version,
                   description, authors_json, loader, icon_path, pack_format,
                   modrinth_project_id, modrinth_version_id, created_at, updated_at
            FROM blobs
            WHERE (?1 IS NULL OR kind = ?1)
              AND (
                  ?2 IS NULL
                  OR LOWER(display_name) LIKE ?2
                  OR LOWER(COALESCE(mod_id, '')) LIKE ?2
                  OR LOWER(COALESCE(description, '')) LIKE ?2
                  OR sha256 LIKE ?2
              )
            ORDER BY updated_at DESC, display_name ASC
            LIMIT ?3
            "#,
        )?;

        let rows = stmt.query_map(params![kind_filter, like_pattern, limit], row_to_blob)?;
        let mut results = Vec::new();
        for row in rows {
            results.push(row?);
        }
        Ok(results)
    }

    /// 批量删除已完成物理清理的 blob 索引记录。
    pub(crate) fn delete_blobs(&self, sha256_list: &[String]) -> Result<usize> {
        if sha256_list.is_empty() {
            return Ok(0);
        }
        let mut conn = self.lock_conn()?;
        let tx = conn.transaction()?;
        let mut deleted = 0usize;
        {
            let mut stmt = tx.prepare("DELETE FROM blobs WHERE sha256 = ?1")?;
            for sha256 in sha256_list {
                deleted += stmt.execute(params![sha256.trim().to_ascii_lowercase()])?;
            }
        }
        tx.commit()?;
        Ok(deleted)
    }

    /// 配置连接 PRAGMA 并执行版本化 Schema 迁移。
    fn initialize_connection(mut conn: Connection, enable_wal: bool) -> Result<Self> {
        conn.busy_timeout(Duration::from_millis(BUSY_TIMEOUT_MS))?;
        conn.execute_batch("PRAGMA foreign_keys = ON;")?;
        if enable_wal {
            conn.execute_batch("PRAGMA journal_mode = WAL; PRAGMA synchronous = NORMAL;")?;
        }
        run_migrations(&mut conn)?;

        Ok(Self {
            conn: Arc::new(Mutex::new(conn)),
        })
    }

    /// 获取内部数据库连接互斥锁。
    pub(super) fn lock_conn(&self) -> Result<MutexGuard<'_, Connection>> {
        self.conn.lock().map_err(|_| ContentError::DatabaseLock)
    }
}

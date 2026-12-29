//! `silex-content`：SilexLauncher 的内容生态引擎（纯 Rust、零 UI 依赖）。
//!
//! 本 crate 严格单向依赖 [`silex_core`]，按 5 大高内聚语义域组织：
//! - `store`：XMCL 式全局内容寻址资源库（CAS）、同盘 NTFS 硬链接引擎、元数据解析与 SQLite 索引
//! - `cache`：SQLite 元数据缓存（分类隔离配额、SWR、合并 LRU Touch）与 128x128 WebP 图标管线
//! - `mcmod`：MC 百科离线索引检索（紧凑 Arena + Protobuf Varint 解码）与直达/搜索 URL 构造
//! - `modrinth`：Modrinth v2 社区资源搜索、详情、前置依赖解析与批量更新
//! - `modpack`：`.mrpack` 整合包安全解压、导入编排与瘦身导出

#![forbid(unsafe_code)]

pub mod cache;
pub mod error;
pub mod mcmod;
pub mod modpack;
pub mod modrinth;
pub mod store;

pub use error::{ContentError, Result};

/// 内部白盒集成测试支持入口（非稳定公共 API，仅用于测试套件）。
#[doc(hidden)]
pub mod test_support {
    use std::sync::MutexGuard;

    use rusqlite::Connection;

    use crate::cache::RemoteCache;
    use crate::error::Result;

    /// 明文 UTF-8 元数据编码标识。
    pub const ENCODING_PLAIN_UTF8: i64 = crate::cache::ENCODING_PLAIN_UTF8;

    /// Raw Deflate 压缩元数据编码标识。
    pub const ENCODING_RAW_DEFLATE: i64 = crate::cache::ENCODING_RAW_DEFLATE;

    /// 获取当前 Unix 秒级时间戳。
    pub fn unix_timestamp_secs() -> i64 {
        crate::cache::unix_timestamp_secs()
    }

    /// 按自定义重编码字节上限执行动图规范化（测试超限降级分支）。
    pub fn transcode_icon_preserving_animation_with_budget(
        raw_bytes: &[u8],
        max_reencoded_bytes: usize,
    ) -> Result<(Vec<u8>, u32, u32, &'static str, bool)> {
        crate::cache::transcode_icon_preserving_animation_with_budget(
            raw_bytes,
            max_reencoded_bytes,
        )
    }

    /// 返回 MC 百科离线索引数据库常驻内存占用估算字节数。
    pub fn database_footprint_bytes() -> usize {
        crate::mcmod::database_footprint_bytes()
    }

    /// 为白盒测试获取 `RemoteCache` 写连接互斥锁（严禁与 [`lock_read_conn`] 同时持有）。
    pub fn lock_write_conn(cache: &RemoteCache) -> Result<MutexGuard<'_, Connection>> {
        cache.lock_write_conn()
    }

    /// 为白盒测试获取 `RemoteCache` 只读连接互斥锁（严禁与 [`lock_write_conn`] 同时持有）。
    pub fn lock_read_conn(cache: &RemoteCache) -> Result<MutexGuard<'_, Connection>> {
        cache.lock_read_conn()
    }

    /// 为白盒测试直接写入或更新 `image_cache` 记录。
    pub fn upsert_image_record(
        cache: &RemoteCache,
        record: &crate::cache::ImageCacheRecord,
    ) -> Result<()> {
        cache.upsert_image_record(record)
    }
}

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

use std::time::{SystemTime, UNIX_EPOCH};

pub use error::{ContentError, Result};

/// 将路径分隔符统一归一化为 `/`（仅用于已校验或内部相对路径的存储键标准化）。
pub(crate) fn normalize_slashes(path: &str) -> String {
    path.replace('\\', "/")
}

/// 返回当前 Unix 秒级时间戳。
pub(crate) fn unix_timestamp_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

#[cfg(test)]
#[path = "../tests/unit/common.rs"]
mod test_common;

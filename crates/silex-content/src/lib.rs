//! `silex-content`：SilexLauncher 的内容生态引擎（纯 Rust、零 UI 依赖）。
//!
//! 本 crate 严格单向依赖 [`silex_core`]，按 3 大高内聚语义域演进：
//! - `store`：XMCL 式全局内容寻址资源库（CAS）、同盘 NTFS 硬链接引擎、元数据解析与 SQLite 索引
//! - `modrinth`：Modrinth v2 社区资源搜索、详情、前置依赖解析与批量更新
//! - `modpack`：`.mrpack` 整合包导入与瘦身导出

#![forbid(unsafe_code)]

pub mod cache;
pub mod error;
pub mod mcmod;
pub mod modpack;
pub mod modrinth;
pub mod store;

pub use error::{ContentError, Result};

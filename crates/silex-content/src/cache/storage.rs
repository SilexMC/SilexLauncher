//! SQLite 与内存底层存储原语子域（Schema 迁移、透明压缩编解码、实时计数器与合并 Touch 队列）。

pub(crate) mod codec;
pub(crate) mod counters;
pub(crate) mod schema;
pub(crate) mod touches;

pub use schema::REMOTE_CACHE_SCHEMA_VERSION;

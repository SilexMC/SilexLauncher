//! Modrinth 社区图标 L1 内存 LRU 缓存、GPUI 资产引用计数管理与批量异步预取管线入口。

mod cache;
mod loader;
mod network;

pub(crate) use self::cache::{CachedIcon, ICON_LRU_CAPACITY, IconLruCache};
pub(crate) use self::loader::{prefetch_current_community_icons, prefetch_icons};

#[cfg(test)]
#[path = "../../../../tests/unit/community/icons.rs"]
mod tests;

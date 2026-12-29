//! 社区图标 L1 内存 LRU 缓存重导出（底层实现位于 `crate::ui::icon_cache`）。

pub use crate::ui::icon_cache::{CachedIcon, IconLruCache};
pub(crate) use crate::ui::icon_cache::{ICON_FAILURE_BACKOFF, ICON_LRU_CAPACITY};

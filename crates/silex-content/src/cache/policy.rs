//! 远程元数据缓存分类配额、硬过期时长与淘汰优先级策略表。

use std::time::Duration;

/// 单条元数据载荷压缩后允许落盘的最大字节数（2 MiB）。
pub(crate) const MAX_SINGLE_METADATA_ENTRY_BYTES: u64 = 2 * 1024 * 1024;

/// 滞后淘汰低水位收口比例（85%）。
pub(crate) const EVICTION_LOW_WATERMARK_PERCENT: u64 = 85;

/// Modrinth 项目元数据分类名。
pub(crate) const CATEGORY_PROJECT: &str = "modrinth:project";

/// 加载器版本列表分类名。
pub(crate) const CATEGORY_LOADER_LIST: &str = "loader:list";

/// Modrinth 项目版本列表分类名。
pub(crate) const CATEGORY_VERSIONS: &str = "modrinth:versions";

/// Modrinth 搜索结果分类名。
pub(crate) const CATEGORY_SEARCH: &str = "modrinth:search";

/// Modrinth 哈希反查未命中（HTTP 404）短时负缓存分类名。
pub(crate) const CATEGORY_HASH_MISS: &str = "modrinth:hash_miss";

/// `modrinth:versions` 分类默认最大条目上限。
pub(crate) const MAX_VERSIONS_ENTRIES: usize = 200;

/// `modrinth:search` 分类硬过期时长（7 天）。
pub(crate) const HARD_TTL_SEARCH: Duration = Duration::from_secs(7 * 24 * 60 * 60);

/// `modrinth:versions` 分类硬过期时长（14 天）。
pub(crate) const HARD_TTL_VERSIONS: Duration = Duration::from_secs(14 * 24 * 60 * 60);

/// `modrinth:project` 分类硬过期时长（30 天）。
pub(crate) const HARD_TTL_PROJECT: Duration = Duration::from_secs(30 * 24 * 60 * 60);

/// `loader:list` 分类硬过期时长（14 天）。
pub(crate) const HARD_TTL_LOADER_LIST: Duration = Duration::from_secs(14 * 24 * 60 * 60);

/// `modrinth:hash_miss` 分类硬过期时长（12 小时）。
pub(crate) const HARD_TTL_HASH_MISS: Duration = Duration::from_secs(12 * 60 * 60);

/// `modrinth:hash_miss` 分类软过期时长（6 小时）。
pub(crate) const SOFT_TTL_HASH_MISS: Duration = Duration::from_secs(6 * 60 * 60);

/// 兜底未知分类硬过期时长（14 天）。
pub(crate) const HARD_TTL_DEFAULT: Duration = Duration::from_secs(14 * 24 * 60 * 60);

/// 所有已显式注册策略的元数据分类列表。
pub(crate) const KNOWN_METADATA_CATEGORIES: [&str; 5] = [
    CATEGORY_PROJECT,
    CATEGORY_LOADER_LIST,
    CATEGORY_VERSIONS,
    CATEGORY_SEARCH,
    CATEGORY_HASH_MISS,
];

/// 元数据缓存分类淘汰优先级（优先级越高越先被淘汰）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) enum EvictionPriority {
    /// 高优先级淘汰（临时搜索与负缓存，最先淘汰）。
    High = 0,
    /// 中等优先级淘汰（版本列表与兜底未知分类）。
    Medium = 1,
    /// 低优先级淘汰（项目详情与加载器列表，尽量保护）。
    Low = 2,
}

/// 单个元数据缓存分类的隔离配额、硬过期时长与淘汰优先级策略。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct CategoryPolicy {
    /// 该分类允许占用的最大落盘字节数（按实际 `size_bytes` 计）。
    pub(crate) max_bytes: u64,
    /// 该分类允许保留的最大条目数。
    pub(crate) max_entries: usize,
    /// 该分类的硬过期时长（超过后由过期清理任务删除）。
    pub(crate) hard_ttl: Duration,
    /// 该分类在总预算超限时的淘汰优先级。
    pub(crate) eviction_priority: EvictionPriority,
}

/// `modrinth:project` 分类策略（8 MiB / 2,500 条 / 30 天 / 保护）。
const POLICY_PROJECT: CategoryPolicy = CategoryPolicy {
    max_bytes: 8 * 1024 * 1024,
    max_entries: 2_500,
    hard_ttl: HARD_TTL_PROJECT,
    eviction_priority: EvictionPriority::Low,
};

/// `loader:list` 分类策略（2 MiB / 300 条 / 14 天 / 保护）。
const POLICY_LOADER_LIST: CategoryPolicy = CategoryPolicy {
    max_bytes: 2 * 1024 * 1024,
    max_entries: 300,
    hard_ttl: HARD_TTL_LOADER_LIST,
    eviction_priority: EvictionPriority::Low,
};

/// `modrinth:versions` 分类策略（14 MiB / 200 条 / 14 天 / 中）。
const POLICY_VERSIONS: CategoryPolicy = CategoryPolicy {
    max_bytes: 14 * 1024 * 1024,
    max_entries: MAX_VERSIONS_ENTRIES,
    hard_ttl: HARD_TTL_VERSIONS,
    eviction_priority: EvictionPriority::Medium,
};

/// `modrinth:search` 分类策略（6 MiB / 300 条 / 7 天 / 高）。
const POLICY_SEARCH: CategoryPolicy = CategoryPolicy {
    max_bytes: 6 * 1024 * 1024,
    max_entries: 300,
    hard_ttl: HARD_TTL_SEARCH,
    eviction_priority: EvictionPriority::High,
};

/// `modrinth:hash_miss` 分类策略（1 MiB / 2,000 条 / 12 小时 / 高）。
const POLICY_HASH_MISS: CategoryPolicy = CategoryPolicy {
    max_bytes: 1024 * 1024,
    max_entries: 2_000,
    hard_ttl: HARD_TTL_HASH_MISS,
    eviction_priority: EvictionPriority::High,
};

/// 兜底未知分类策略（1 MiB / 200 条 / 14 天 / 中）。
const POLICY_DEFAULT: CategoryPolicy = CategoryPolicy {
    max_bytes: 1024 * 1024,
    max_entries: 200,
    hard_ttl: HARD_TTL_DEFAULT,
    eviction_priority: EvictionPriority::Medium,
};

/// 查询指定元数据分类的治理策略；未显式注册的分类返回兜底默认策略。
pub(crate) fn policy_for_category(category: &str) -> CategoryPolicy {
    match category {
        CATEGORY_PROJECT => POLICY_PROJECT,
        CATEGORY_LOADER_LIST => POLICY_LOADER_LIST,
        CATEGORY_VERSIONS => POLICY_VERSIONS,
        CATEGORY_SEARCH => POLICY_SEARCH,
        CATEGORY_HASH_MISS => POLICY_HASH_MISS,
        _ => POLICY_DEFAULT,
    }
}

/// 计算字节配额高水位对应的 85% 低水位收口目标。
pub(crate) const fn low_watermark_bytes(limit: u64) -> u64 {
    limit.saturating_mul(EVICTION_LOW_WATERMARK_PERCENT) / 100
}

/// 计算条目数高水位对应的 85% 低水位收口目标。
pub(crate) const fn low_watermark_entries(limit: usize) -> u64 {
    (limit as u64).saturating_mul(EVICTION_LOW_WATERMARK_PERCENT) / 100
}

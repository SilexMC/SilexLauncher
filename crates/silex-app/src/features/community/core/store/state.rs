//! 社区资源状态实体的 5 个纯 Rust 值组合子状态定义。

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::Instant;

use silex_content::modrinth::{
    DependencyPlan, ProjectDetail, ProjectType, ProjectVersion, SearchHit, SearchSort,
};
use tokio_util::sync::CancellationToken;

use crate::features::community::core::icons::{ICON_LRU_CAPACITY, IconLruCache};
use crate::features::community::core::installed::InstalledResourcesSnapshot;
use crate::features::community::core::model::version_grouping::CachedDetailGroups;
use crate::features::community::core::prefetch::PrefetchRegistry;
use crate::features::community::core::store::DetailVersionFilter;
use crate::features::community::core::store::l1_cache::CommunityL1Cache;

/// 社区检索条件、分页、搜索结果与请求代次状态。
pub struct CommunitySearchState {
    /// 当前社区项目类型。
    pub project_type: ProjectType,
    pub(in crate::features::community) loaded_project_type: Option<ProjectType>,
    /// 搜索关键词。
    pub query: String,
    /// 目标 Minecraft 版本筛选。
    pub game_version: Option<String>,
    /// 目标加载器筛选。
    pub loader: Option<String>,
    /// 分类标签筛选列表。
    pub categories: Vec<String>,
    pub(in crate::features::community) sort: SearchSort,
    /// 分页偏移量。
    pub offset: u32,
    /// 单页条目上限。
    pub limit: u32,
    pub(in crate::features::community) total_hits: u32,
    /// 当前页搜索结果列表。
    pub hits: Vec<SearchHit>,
    pub(in crate::features::community) searching: bool,
    pub(in crate::features::community) cancel: Option<CancellationToken>,
    pub(in crate::features::community) seq: u64,
    pub(in crate::features::community) filter_sync_seq: u64,
}

impl CommunitySearchState {
    /// 按单页条数上限构造默认检索状态。
    pub(super) fn with_limit(limit: u32) -> Self {
        Self {
            project_type: ProjectType::Mod,
            loaded_project_type: None,
            query: String::new(),
            game_version: None,
            loader: None,
            categories: Vec::new(),
            sort: SearchSort::Relevance,
            offset: 0,
            limit: limit.clamp(1, 100),
            total_hits: 0,
            hits: Vec::new(),
            searching: false,
            cancel: None,
            seq: 0,
            filter_sync_seq: 0,
        }
    }
}

/// 社区项目详情、版本分组、前置依赖与加载态状态。
pub struct CommunityDetailState {
    pub(in crate::features::community) selected_project: Option<Arc<ProjectDetail>>,
    pub(in crate::features::community) selected_versions: Arc<[ProjectVersion]>,
    pub(in crate::features::community) cached_groups: Option<Arc<CachedDetailGroups>>,
    /// 已缓存的前置依赖项目详情映射。
    pub dependency_projects: HashMap<String, Arc<ProjectDetail>>,
    pub(in crate::features::community) dep_in_flight: HashSet<String>,
    pub(in crate::features::community) expanded_version_groups: Arc<HashSet<String>>,
    pub(in crate::features::community) dep_section_overrides: Arc<HashMap<String, bool>>,
    pub(in crate::features::community) version_filter: DetailVersionFilter,
    pub(in crate::features::community) loading: bool,
    pub(in crate::features::community) cancel: Option<CancellationToken>,
    pub(in crate::features::community) seq: u64,
}

impl CommunityDetailState {
    /// 构造默认空白详情状态。
    pub(super) fn new() -> Self {
        Self {
            selected_project: None,
            selected_versions: Arc::from([]),
            cached_groups: None,
            dependency_projects: HashMap::new(),
            dep_in_flight: HashSet::new(),
            expanded_version_groups: Arc::new(HashSet::new()),
            dep_section_overrides: Arc::new(HashMap::new()),
            version_filter: DetailVersionFilter::All,
            loading: false,
            cancel: None,
            seq: 0,
        }
    }
}

/// 社区资源目标实例、依赖预检与安装任务跟踪状态。
pub(in crate::features::community) struct CommunityInstallState {
    pub(in crate::features::community) target_instance_id: Option<String>,
    pub(in crate::features::community) target_world_folder: Option<String>,
    pub(in crate::features::community) dependency_plan: Option<Arc<DependencyPlan>>,
    pub(in crate::features::community) planned_version_id: Option<String>,
    pub(in crate::features::community) planning_deps: bool,
    pub(in crate::features::community) installing: bool,
    pub(in crate::features::community) installing_project_ids: HashSet<String>,
    pub(in crate::features::community) installed_snapshot: Arc<InstalledResourcesSnapshot>,
    pub(in crate::features::community) installed_refresh_seq: u64,
    pub(in crate::features::community) installed_loading: bool,
}

impl CommunityInstallState {
    /// 构造默认安装与已安装快照状态。
    pub(super) fn new() -> Self {
        Self {
            target_instance_id: None,
            target_world_folder: None,
            dependency_plan: None,
            planned_version_id: None,
            planning_deps: false,
            installing: false,
            installing_project_ids: HashSet::new(),
            installed_snapshot: Arc::new(InstalledResourcesSnapshot::default()),
            installed_refresh_seq: 0,
            installed_loading: false,
        }
    }
}

/// 社区资源 L1 图标 LRU 缓存、在途去重与失败退避状态。
pub(in crate::features::community) struct CommunityIconCacheState {
    pub(in crate::features::community) lru: IconLruCache,
    pub(in crate::features::community) in_flight: HashSet<String>,
    pub(in crate::features::community) failed_until: HashMap<String, Instant>,
    pub(in crate::features::community) batch_cancel: Option<CancellationToken>,
    pub(in crate::features::community) detail_cancel: Option<CancellationToken>,
    pub(in crate::features::community) cache_epoch: u64,
}

impl CommunityIconCacheState {
    /// 构造默认图标缓存状态。
    pub(super) fn new() -> Self {
        Self {
            lru: IconLruCache::new(ICON_LRU_CAPACITY),
            in_flight: HashSet::new(),
            failed_until: HashMap::new(),
            batch_cancel: None,
            detail_cancel: None,
            cache_epoch: 0,
        }
    }
}

/// 社区列表批量预热、悬停防抖与 L1/单飞缓存状态。
pub(in crate::features::community) struct CommunityPrefetchState {
    pub(in crate::features::community) batch_cancel: Option<CancellationToken>,
    pub(in crate::features::community) hover_debounce_cancel: Option<CancellationToken>,
    pub(in crate::features::community) registry: Arc<PrefetchRegistry>,
    pub(in crate::features::community) l1_cache: Arc<CommunityL1Cache>,
}

impl CommunityPrefetchState {
    /// 构造默认预取与 L1 缓存状态。
    pub(super) fn new() -> Self {
        Self {
            batch_cancel: None,
            hover_debounce_cancel: None,
            registry: Arc::new(PrefetchRegistry::new()),
            l1_cache: Arc::new(CommunityL1Cache::new()),
        }
    }
}

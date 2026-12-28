//! Modrinth 社区资源检索状态实体与筛选、详情、图标批处理状态管理。

pub(crate) mod cache;
mod detail;
mod icons;
pub(crate) mod l1_cache;
mod lifecycle;

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::Instant;

use gpui_kit::Context;
use silex_content::modrinth::{
    DependencyPlan, ProjectDetail, ProjectType, ProjectVersion, SearchHit, SearchQuery, SearchSort,
};
use tokio_util::sync::CancellationToken;

use crate::features::community::core::icons::{ICON_LRU_CAPACITY, IconLruCache};
use crate::features::community::core::installed::InstalledResourcesSnapshot;
use crate::features::community::core::model::version_grouping::CachedDetailGroups;
use crate::features::community::core::prefetch::PrefetchRegistry;
use crate::features::community::core::store::l1_cache::CommunityL1Cache;
use crate::features::downloads::DownloadCategory;

/// 社区资源详情页的快速游戏版本筛选状态。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) enum DetailVersionFilter {
    /// 显示全部版本分组。
    #[default]
    All,
    /// 仅显示指定正式版大版本系列（如 `1.20`、`26.4`）。
    Series(String),
    /// 仅显示快照/预览版分组。
    Snapshots,
}

/// 将下载中心左侧分类映射为 Modrinth 项目类型。
pub const fn category_to_project_type(category: DownloadCategory) -> Option<ProjectType> {
    match category {
        DownloadCategory::Mods => Some(ProjectType::Mod),
        DownloadCategory::Modpacks => Some(ProjectType::Modpack),
        DownloadCategory::Datapacks => Some(ProjectType::DataPack),
        DownloadCategory::Resourcepacks => Some(ProjectType::ResourcePack),
        DownloadCategory::Shaders => Some(ProjectType::Shader),
        DownloadCategory::Minecraft | DownloadCategory::Tasks => None,
    }
}

/// Modrinth 社区生态状态实体。
pub struct CommunityStoreState {
    /// 当前社区项目类型。
    pub project_type: ProjectType,
    pub(crate) loaded_project_type: Option<ProjectType>,
    /// 搜索关键词。
    pub query: String,
    /// 目标 Minecraft 版本筛选。
    pub game_version: Option<String>,
    /// 目标加载器筛选。
    pub loader: Option<String>,
    /// 分类标签筛选列表。
    pub categories: Vec<String>,
    pub(crate) sort: SearchSort,
    /// 分页偏移量。
    pub offset: u32,
    /// 单页条目上限。
    pub limit: u32,
    pub(crate) total_hits: u32,
    /// 当前页搜索结果列表。
    pub hits: Vec<SearchHit>,
    pub(crate) searching: bool,
    pub(crate) selected_project: Option<Arc<ProjectDetail>>,
    pub(crate) selected_versions: Arc<[ProjectVersion]>,
    pub(crate) cached_detail_groups: Option<Arc<CachedDetailGroups>>,
    /// 已缓存的前置依赖项目详情映射。
    pub dependency_projects: HashMap<String, Arc<ProjectDetail>>,
    pub(crate) dep_in_flight: HashSet<String>,
    pub(crate) expanded_version_groups: HashSet<String>,
    pub(crate) dep_section_overrides: HashMap<String, bool>,
    pub(crate) detail_version_filter: DetailVersionFilter,
    pub(crate) detail_loading: bool,
    pub(crate) target_instance_id: Option<String>,
    pub(crate) target_world_folder: Option<String>,
    pub(crate) dependency_plan: Option<Arc<DependencyPlan>>,
    pub(crate) planned_version_id: Option<String>,
    pub(crate) planning_deps: bool,
    pub(crate) installing: bool,
    pub(crate) installing_project_ids: HashSet<String>,
    pub(crate) installed_snapshot: Arc<InstalledResourcesSnapshot>,
    pub(crate) installed_refresh_seq: u64,
    pub(crate) installed_loading: bool,
    pub(crate) last_error: Option<String>,
    pub(crate) search_cancel: Option<CancellationToken>,
    pub(crate) search_seq: u64,
    pub(crate) detail_cancel: Option<CancellationToken>,
    pub(crate) detail_seq: u64,
    pub(crate) filter_sync_seq: u64,
    pub(crate) icon_lru: IconLruCache,
    pub(crate) icon_in_flight: HashSet<String>,
    pub(crate) icon_failed_until: HashMap<String, Instant>,
    pub(crate) icon_batch_cancel: Option<CancellationToken>,
    pub(crate) detail_icon_cancel: Option<CancellationToken>,
    pub(crate) icon_cache_epoch: u64,
    pub(crate) batch_prefetch_cancel: Option<CancellationToken>,
    pub(crate) hover_debounce_cancel: Option<CancellationToken>,
    pub(crate) prefetch_registry: Arc<PrefetchRegistry>,
    pub(crate) l1_cache: Arc<CommunityL1Cache>,
}

impl CommunityStoreState {
    /// 构造默认 Modrinth 状态实体。
    #[allow(dead_code)]
    pub fn new() -> Self {
        Self::with_limit(20)
    }

    /// 构造指定单页条数（自动钳制在 `1..=100`）的 Modrinth 状态实体。
    pub fn with_limit(limit: u32) -> Self {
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
            selected_project: None,
            selected_versions: Arc::from([]),
            cached_detail_groups: None,
            dependency_projects: HashMap::new(),
            dep_in_flight: HashSet::new(),
            expanded_version_groups: HashSet::new(),
            dep_section_overrides: HashMap::new(),
            detail_version_filter: DetailVersionFilter::All,
            detail_loading: false,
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
            last_error: None,
            search_cancel: None,
            search_seq: 0,
            detail_cancel: None,
            detail_seq: 0,
            filter_sync_seq: 0,
            icon_lru: IconLruCache::new(ICON_LRU_CAPACITY),
            icon_in_flight: HashSet::new(),
            icon_failed_until: HashMap::new(),
            icon_batch_cancel: None,
            detail_icon_cancel: None,
            icon_cache_epoch: 0,
            batch_prefetch_cancel: None,
            hover_debounce_cancel: None,
            prefetch_registry: Arc::new(PrefetchRegistry::new()),
            l1_cache: Arc::new(CommunityL1Cache::new()),
        }
    }

    /// 取消进行中的搜索列表批量预热任务。
    pub(crate) fn cancel_batch_prefetch(&mut self) {
        if let Some(prev) = self.batch_prefetch_cancel.take() {
            prev.cancel();
        }
    }

    /// 取消上一次搜索列表批量预热并创建新的取消令牌。
    pub(crate) fn reset_batch_prefetch(&mut self) -> CancellationToken {
        self.cancel_batch_prefetch();
        let next = CancellationToken::new();
        self.batch_prefetch_cancel = Some(next.clone());
        next
    }

    /// 取消尚未触发的悬停防抖定时器（不取消已在途的悬停预取请求）。
    pub(crate) fn cancel_hover_prefetch_debounce(&mut self) {
        if let Some(prev) = self.hover_debounce_cancel.take() {
            prev.cancel();
        }
    }

    /// 重置悬停预取防抖定时器并创建新的取消令牌。
    pub(crate) fn reset_hover_prefetch_debounce(&mut self) -> CancellationToken {
        self.cancel_hover_prefetch_debounce();
        let next = CancellationToken::new();
        self.hover_debounce_cancel = Some(next.clone());
        next
    }

    /// 离开社区资源页时取消未完成的批量预热与悬停防抖定时器。
    pub(crate) fn cancel_prefetches(&mut self) {
        self.cancel_batch_prefetch();
        self.cancel_hover_prefetch_debounce();
    }

    /// 取消进行中的搜索请求、搜索图标预取批次与列表批量预热，并递增搜索代次。
    pub(crate) fn cancel_search(&mut self) -> u64 {
        if let Some(prev) = self.search_cancel.take() {
            prev.cancel();
        }
        if let Some(prev) = self.icon_batch_cancel.take() {
            prev.cancel();
        }
        self.cancel_prefetches();
        self.search_seq = self.search_seq.wrapping_add(1);
        self.search_seq
    }

    /// 取消进行中的项目详情请求与详情图标预取批次，并递增详情代次。
    pub(crate) fn cancel_detail(&mut self) -> u64 {
        if let Some(prev) = self.detail_cancel.take() {
            prev.cancel();
        }
        if let Some(prev) = self.detail_icon_cancel.take() {
            prev.cancel();
        }
        self.detail_seq = self.detail_seq.wrapping_add(1);
        self.detail_seq
    }

    /// 按指定实例预设搜索筛选（用于实例详情页点击「浏览内容」时直达匹配版本与加载器）。
    pub(crate) fn preset_for_instance(
        &mut self,
        project_type: ProjectType,
        instance_id: String,
        mc_version: String,
        loader: Option<String>,
        cx: &mut Context<Self>,
    ) {
        self.cancel_search();
        self.cancel_detail();
        self.project_type = project_type;
        self.target_instance_id = Some(instance_id);
        self.target_world_folder = None;
        self.game_version = Some(mc_version).filter(|s| !s.trim().is_empty());
        self.loader = if matches!(project_type, ProjectType::Mod | ProjectType::Modpack) {
            loader
        } else {
            None
        };
        self.categories.clear();
        self.offset = 0;
        self.total_hits = 0;
        self.hits.clear();
        self.searching = false;
        self.reset_detail_fields();
        self.last_error = None;
        self.filter_sync_seq = self.filter_sync_seq.wrapping_add(1);
        cx.notify();
    }

    /// 根据当前筛选状态构建强类型 [`SearchQuery`]。
    pub fn build_search_query(&self) -> SearchQuery {
        let trimmed = self.query.trim();
        let query = if trimmed.is_empty() {
            None
        } else {
            Some(trimmed.to_owned())
        };
        let game_versions = self
            .game_version
            .as_deref()
            .map(str::trim)
            .filter(|v| !v.is_empty())
            .map(str::to_owned)
            .into_iter()
            .collect();
        let loaders = self
            .loader
            .as_deref()
            .map(str::trim)
            .filter(|v| !v.is_empty())
            .map(str::to_owned)
            .into_iter()
            .collect();
        let categories = self
            .categories
            .iter()
            .map(|c| c.trim())
            .filter(|c| !c.is_empty())
            .map(str::to_owned)
            .collect();

        SearchQuery {
            query,
            project_type: Some(self.project_type),
            game_versions,
            loaders,
            categories,
            extra_facets: Vec::new(),
            index: self.sort,
            offset: self.offset,
            limit: self.limit,
        }
    }

    /// 切换项目类型并立即清空旧结果、取消在途请求、重置详情态与筛选。
    pub(crate) fn set_project_type(&mut self, project_type: ProjectType, cx: &mut Context<Self>) {
        if self.project_type != project_type {
            self.cancel_search();
            self.cancel_detail();
            self.project_type = project_type;
            self.offset = 0;
            self.total_hits = 0;
            self.hits.clear();
            self.searching = false;
            self.loader = None;
            self.categories.clear();
            self.reset_detail_fields();
            self.last_error = None;
            cx.notify();
        }
    }

    /// 更新搜索关键词。
    pub(crate) fn set_query(&mut self, query: String, cx: &mut Context<Self>) {
        if self.query != query {
            self.query = query;
            cx.notify();
        }
    }

    /// 设置 Minecraft 版本筛选并重置分页。
    pub(crate) fn set_game_version(&mut self, ver: Option<String>, cx: &mut Context<Self>) {
        if self.game_version != ver {
            self.game_version = ver;
            self.offset = 0;
            self.cached_detail_groups = None;
            cx.notify();
        }
    }

    /// 设置加载器筛选并重置分页。
    pub(crate) fn set_loader(&mut self, loader: Option<String>, cx: &mut Context<Self>) {
        if self.loader != loader {
            self.loader = loader;
            self.offset = 0;
            self.cached_detail_groups = None;
            cx.notify();
        }
    }

    /// 切换某个分类标签的选中态（支持多选）并重置分页。
    pub(crate) fn toggle_category(&mut self, category: String, cx: &mut Context<Self>) {
        if let Some(pos) = self.categories.iter().position(|c| c == &category) {
            self.categories.remove(pos);
        } else {
            self.categories.push(category);
        }
        self.offset = 0;
        cx.notify();
    }

    /// 清空已选分类标签并重置分页。
    pub(crate) fn clear_categories(&mut self, cx: &mut Context<Self>) {
        if !self.categories.is_empty() {
            self.categories.clear();
            self.offset = 0;
            cx.notify();
        }
    }

    /// 设置排序方式并重置分页。
    pub(crate) fn set_sort(&mut self, sort: SearchSort, cx: &mut Context<Self>) {
        if self.sort != sort {
            self.sort = sort;
            self.offset = 0;
            cx.notify();
        }
    }

    /// 清空全部筛选项并将排序与分页恢复默认。
    pub(crate) fn clear_filters(&mut self, cx: &mut Context<Self>) {
        self.game_version = None;
        self.loader = None;
        self.categories.clear();
        self.sort = SearchSort::Relevance;
        self.offset = 0;
        self.cached_detail_groups = None;
        cx.notify();
    }

    /// 判断当前是否激活了任意非默认筛选条件。
    pub(crate) fn has_active_filters(&self) -> bool {
        self.game_version.is_some()
            || self.loader.is_some()
            || !self.categories.is_empty()
            || self.sort != SearchSort::Relevance
    }
}

impl Default for CommunityStoreState {
    fn default() -> Self {
        Self::new()
    }
}

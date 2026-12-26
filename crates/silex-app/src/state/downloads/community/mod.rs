//! 社区资源检索、项目详情与依赖安装状态实体（当前接入 Modrinth，预留多源扩展口）。

pub(crate) mod actions;
pub(crate) mod facets;
pub(crate) mod helpers;
pub(crate) mod icons;
pub(crate) mod install;

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::Instant;

use gpui_kit::{Context, Image};
use silex_content::modrinth::{
    DependencyPlan, ProjectDetail, ProjectType, ProjectVersion, SearchHit, SearchQuery, SearchSort,
};
use tokio_util::sync::CancellationToken;

use crate::state::downloads::DownloadCategory;
use crate::state::downloads::community::icons::{ICON_LRU_CAPACITY, IconLruCache};

#[allow(unused_imports)]
pub(crate) use helpers::{
    FilterOption, PaginationInfo, VersionMcGroup, available_mc_versions, build_install_target,
    category_options_for, collect_detail_version_filters, compute_pagination, format_compact_count,
    format_file_size, group_versions_by_mc, instance_loader_slug, is_release_mc_version,
    loader_options_for, mc_version_major_series, prioritize_groups_for_target,
    required_dependency_count,
};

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
pub(crate) const fn category_to_project_type(category: DownloadCategory) -> Option<ProjectType> {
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
pub(crate) struct CommunityStoreState {
    /// 当前搜索的项目类型。
    pub(crate) project_type: ProjectType,
    /// 已发起过搜索的项目类型（用于切换左侧分类时按需自动拉取）。
    pub(crate) loaded_project_type: Option<ProjectType>,
    /// 搜索关键词。
    pub(crate) query: String,
    /// 可选 Minecraft 版本筛选。
    pub(crate) game_version: Option<String>,
    /// 可选加载器筛选（如 `fabric` / `neoforge` / `forge`）。
    pub(crate) loader: Option<String>,
    /// 可选分类标签多选筛选。
    pub(crate) categories: Vec<String>,
    /// 排序维度。
    pub(crate) sort: SearchSort,
    /// 分页偏移量。
    pub(crate) offset: u32,
    /// 单页返回条数。
    pub(crate) limit: u32,
    /// 总命中条目数。
    pub(crate) total_hits: u32,
    /// 当前页搜索结果。
    pub(crate) hits: Vec<SearchHit>,
    /// 是否正在搜索。
    pub(crate) searching: bool,
    /// 当前打开详情的项目信息。
    pub(crate) selected_project: Option<ProjectDetail>,
    /// 当前打开项目的版本列表。
    pub(crate) selected_versions: Vec<ProjectVersion>,
    /// 当前项目各版本引用的前置资源元数据缓存（按项目 ID 索引）。
    pub(crate) dependency_projects: HashMap<String, ProjectDetail>,
    /// 详情页中已展开的 MC 版本分组键集合。
    pub(crate) expanded_version_groups: HashSet<String>,
    /// 详情页分组内「必要/可选前置资源」子面板的展开覆盖状态。
    pub(crate) dep_section_overrides: HashMap<String, bool>,
    /// 详情页顶部快速版本筛选条件。
    pub(crate) detail_version_filter: DetailVersionFilter,
    /// 是否正在加载项目详情与版本列表。
    pub(crate) detail_loading: bool,
    /// 目标安装实例稳定 ID。
    pub(crate) target_instance_id: Option<String>,
    /// 数据包可选目标存档文件夹名。
    pub(crate) target_world_folder: Option<String>,
    /// 最近一次预解析的前置依赖计划。
    pub(crate) dependency_plan: Option<DependencyPlan>,
    /// 最近一次预检前置依赖所对应的版本 ID。
    pub(crate) planned_version_id: Option<String>,
    /// 是否正在预解析前置依赖。
    pub(crate) planning_deps: bool,
    /// 是否正在下载并安装资源。
    pub(crate) installing: bool,
    /// 最近一次错误信息。
    pub(crate) last_error: Option<String>,
    /// 进行中的搜索请求取消令牌。
    pub(crate) search_cancel: Option<CancellationToken>,
    /// 单调递增的搜索请求代次（防止旧请求回写覆盖新分类结果）。
    pub(crate) search_seq: u64,
    /// 进行中的项目详情请求取消令牌。
    pub(crate) detail_cancel: Option<CancellationToken>,
    /// 单调递增的项目详情请求代次（防止切页后旧详情弹窗回写）。
    pub(crate) detail_seq: u64,
    /// 程序化预填筛选条件时的同步代次（通知 `DownloadsPage` 同步输入框与下拉控件）。
    pub(crate) filter_sync_seq: u64,
    /// L1 内存图标 LRU 缓存（按 `icon_url` 索引）。
    pub(crate) icon_lru: IconLruCache,
    /// 当前正在加载/转码中的图标 URL 集合（防止重复派生任务）。
    pub(crate) icon_in_flight: HashSet<String>,
    /// 图标拉取失败的退避截止时间映射（避免不可达图标在重绘时死循环）。
    pub(crate) icon_failed_until: HashMap<String, Instant>,
    /// 当前搜索结果批次的图标预取取消令牌（新搜索或切分类时取消旧批次）。
    pub(crate) icon_batch_cancel: Option<CancellationToken>,
    /// 当前详情页及依赖卡片的图标预取取消令牌。
    pub(crate) detail_icon_cancel: Option<CancellationToken>,
    /// 图标缓存清空代次（防止清空前在途任务完成后回写旧图）。
    pub(crate) icon_cache_epoch: u64,
}

impl CommunityStoreState {
    /// 构造默认 Modrinth 状态实体。
    #[allow(dead_code)]
    pub(crate) fn new() -> Self {
        Self::with_limit(20)
    }

    /// 构造指定单页条数（自动钳制在 `1..=100`）的 Modrinth 状态实体。
    pub(crate) fn with_limit(limit: u32) -> Self {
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
            selected_versions: Vec::new(),
            dependency_projects: HashMap::new(),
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
        }
    }

    /// 从 L1 LRU 缓存读取已就绪的项目图标。
    pub(crate) fn cached_icon(&self, url: &str) -> Option<Arc<Image>> {
        let trimmed = url.trim();
        if trimmed.is_empty() {
            return None;
        }
        self.icon_lru.get(trimmed)
    }

    /// 清空 L1 内存图标缓存、失败退避记录并取消在途图标拉取。
    #[allow(dead_code)]
    pub(crate) fn clear_icon_cache(&mut self) {
        if let Some(prev) = self.icon_batch_cancel.take() {
            prev.cancel();
        }
        if let Some(prev) = self.detail_icon_cancel.take() {
            prev.cancel();
        }
        self.icon_lru.clear();
        self.icon_in_flight.clear();
        self.icon_failed_until.clear();
        self.icon_cache_epoch = self.icon_cache_epoch.wrapping_add(1);
    }

    /// 取消前一批次搜索图标预取并生成新的批次取消令牌。
    pub(crate) fn reset_search_icon_batch(&mut self) -> CancellationToken {
        if let Some(prev) = self.icon_batch_cancel.take() {
            prev.cancel();
        }
        let next = CancellationToken::new();
        self.icon_batch_cancel = Some(next.clone());
        next
    }

    /// 取消前一批次详情页图标预取并生成新的批次取消令牌。
    pub(crate) fn reset_detail_icon_batch(&mut self) -> CancellationToken {
        if let Some(prev) = self.detail_icon_cancel.take() {
            prev.cancel();
        }
        let next = CancellationToken::new();
        self.detail_icon_cancel = Some(next.clone());
        next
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
        if let Some(prev) = self.search_cancel.take() {
            prev.cancel();
        }
        if let Some(prev) = self.detail_cancel.take() {
            prev.cancel();
        }
        if let Some(prev) = self.icon_batch_cancel.take() {
            prev.cancel();
        }
        if let Some(prev) = self.detail_icon_cancel.take() {
            prev.cancel();
        }
        self.search_seq = self.search_seq.wrapping_add(1);
        self.detail_seq = self.detail_seq.wrapping_add(1);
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
        self.selected_project = None;
        self.selected_versions.clear();
        self.dependency_projects.clear();
        self.expanded_version_groups.clear();
        self.dep_section_overrides.clear();
        self.detail_version_filter = DetailVersionFilter::All;
        self.detail_loading = false;
        self.dependency_plan = None;
        self.planned_version_id = None;
        self.last_error = None;
        self.filter_sync_seq = self.filter_sync_seq.wrapping_add(1);
        cx.notify();
    }

    /// 根据当前筛选状态构建强类型 [`SearchQuery`]。
    pub(crate) fn build_search_query(&self) -> SearchQuery {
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
            if let Some(prev) = self.search_cancel.take() {
                prev.cancel();
            }
            if let Some(prev) = self.detail_cancel.take() {
                prev.cancel();
            }
            if let Some(prev) = self.icon_batch_cancel.take() {
                prev.cancel();
            }
            if let Some(prev) = self.detail_icon_cancel.take() {
                prev.cancel();
            }
            self.search_seq = self.search_seq.wrapping_add(1);
            self.detail_seq = self.detail_seq.wrapping_add(1);
            self.project_type = project_type;
            self.offset = 0;
            self.total_hits = 0;
            self.hits.clear();
            self.searching = false;
            self.loader = None;
            self.categories.clear();
            self.selected_project = None;
            self.selected_versions.clear();
            self.dependency_projects.clear();
            self.expanded_version_groups.clear();
            self.dep_section_overrides.clear();
            self.detail_version_filter = DetailVersionFilter::All;
            self.detail_loading = false;
            self.dependency_plan = None;
            self.planned_version_id = None;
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
            cx.notify();
        }
    }

    /// 设置加载器筛选并重置分页。
    pub(crate) fn set_loader(&mut self, loader: Option<String>, cx: &mut Context<Self>) {
        if self.loader != loader {
            self.loader = loader;
            self.offset = 0;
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
        cx.notify();
    }

    /// 判断当前是否激活了任意非默认筛选条件。
    pub(crate) fn has_active_filters(&self) -> bool {
        self.game_version.is_some()
            || self.loader.is_some()
            || !self.categories.is_empty()
            || self.sort != SearchSort::Relevance
    }

    /// 选择目标安装实例，同步清空已选存档与过期依赖预检。
    pub(crate) fn set_target_instance(
        &mut self,
        instance_id: Option<String>,
        cx: &mut Context<Self>,
    ) {
        if self.target_instance_id != instance_id {
            self.target_instance_id = instance_id;
            self.target_world_folder = None;
            self.dependency_plan = None;
            self.planned_version_id = None;
            cx.notify();
        }
    }

    /// 选择数据包目标存档文件夹，清空过期依赖预检。
    pub(crate) fn set_target_world(
        &mut self,
        world_folder: Option<String>,
        cx: &mut Context<Self>,
    ) {
        if self.target_world_folder != world_folder {
            self.target_world_folder = world_folder;
            self.dependency_plan = None;
            self.planned_version_id = None;
            cx.notify();
        }
    }

    /// 切换详情页顶部快速版本筛选条件。
    pub(crate) fn set_detail_version_filter(
        &mut self,
        filter: DetailVersionFilter,
        cx: &mut Context<Self>,
    ) {
        if self.detail_version_filter != filter {
            self.detail_version_filter = filter;
            cx.notify();
        }
    }

    /// 查询分组内前置资源子面板当前是否处于展开状态。
    pub(crate) fn is_dep_section_open(&self, key: &str, default_open: bool) -> bool {
        self.dep_section_overrides
            .get(key)
            .copied()
            .unwrap_or(default_open)
    }

    /// 切换分组内前置资源子面板的展开/收起状态。
    pub(crate) fn toggle_dep_section(
        &mut self,
        key: &str,
        default_open: bool,
        cx: &mut Context<Self>,
    ) {
        let cur = self.is_dep_section_open(key, default_open);
        self.dep_section_overrides.insert(key.to_owned(), !cur);
        cx.notify();
    }

    /// 仅展开指定的版本分组键（用于切换目标实例时自动展开推荐组）。
    pub(crate) fn set_expanded_single_group(&mut self, key: Option<String>, cx: &mut Context<Self>) {
        self.expanded_version_groups.clear();
        if let Some(k) = key {
            self.expanded_version_groups.insert(k);
        }
        cx.notify();
    }

    /// 展开或折叠详情页中的某个 MC 版本分组。
    pub(crate) fn toggle_version_group(&mut self, mc_version: &str, cx: &mut Context<Self>) {
        if !self.expanded_version_groups.remove(mc_version) {
            self.expanded_version_groups.insert(mc_version.to_owned());
        }
        cx.notify();
    }

    /// 清除当前展示的前置依赖预检结果。
    pub(crate) fn clear_dependency_plan(&mut self, cx: &mut Context<Self>) {
        if self.dependency_plan.is_some() || self.planned_version_id.is_some() {
            self.dependency_plan = None;
            self.planned_version_id = None;
            cx.notify();
        }
    }

    /// 关闭项目详情返回列表视图（同时取消在途详情拉取）。
    pub(crate) fn close_detail(&mut self, cx: &mut Context<Self>) {
        if let Some(prev) = self.detail_cancel.take() {
            prev.cancel();
        }
        if let Some(prev) = self.detail_icon_cancel.take() {
            prev.cancel();
        }
        self.detail_seq = self.detail_seq.wrapping_add(1);
        if self.selected_project.is_some()
            || !self.selected_versions.is_empty()
            || self.detail_loading
        {
            self.selected_project = None;
            self.selected_versions.clear();
            self.dependency_projects.clear();
            self.expanded_version_groups.clear();
            self.dep_section_overrides.clear();
            self.detail_version_filter = DetailVersionFilter::All;
            self.dependency_plan = None;
            self.planned_version_id = None;
            self.detail_loading = false;
            cx.notify();
        }
    }
}

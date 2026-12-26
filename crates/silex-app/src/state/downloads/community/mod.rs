//! 社区资源检索、项目详情与依赖安装状态实体（当前接入 Modrinth，预留多源扩展口）。

pub(crate) mod actions;
pub(crate) mod facets;
pub(crate) mod helpers;
pub(crate) mod install;

use std::collections::HashSet;

use gpui_kit::Context;
use silex_content::modrinth::{
    DependencyPlan, ProjectDetail, ProjectType, ProjectVersion, SearchHit, SearchQuery, SearchSort,
};
use tokio_util::sync::CancellationToken;

use crate::state::downloads::DownloadCategory;

#[allow(unused_imports)]
pub(crate) use helpers::{
    FilterOption, PaginationInfo, VersionMcGroup, available_mc_versions, build_install_target,
    category_options_for, compute_pagination, format_compact_count, format_file_size,
    group_versions_by_mc, loader_options_for, required_dependency_count,
};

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
    /// 可选分类标签筛选。
    pub(crate) category: Option<String>,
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
    /// 详情页中已展开的 MC 版本分组键集合。
    pub(crate) expanded_version_groups: HashSet<String>,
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
            category: None,
            sort: SearchSort::Relevance,
            offset: 0,
            limit: limit.clamp(1, 100),
            total_hits: 0,
            hits: Vec::new(),
            searching: false,
            selected_project: None,
            selected_versions: Vec::new(),
            expanded_version_groups: HashSet::new(),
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
        }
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
            .category
            .as_deref()
            .map(str::trim)
            .filter(|v| !v.is_empty())
            .map(str::to_owned)
            .into_iter()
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
            self.search_seq = self.search_seq.wrapping_add(1);
            self.detail_seq = self.detail_seq.wrapping_add(1);
            self.project_type = project_type;
            self.offset = 0;
            self.total_hits = 0;
            self.hits.clear();
            self.searching = false;
            self.loader = None;
            self.category = None;
            self.selected_project = None;
            self.selected_versions.clear();
            self.expanded_version_groups.clear();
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

    /// 设置分类标签筛选并重置分页。
    pub(crate) fn set_category(&mut self, category: Option<String>, cx: &mut Context<Self>) {
        if self.category != category {
            self.category = category;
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
        self.category = None;
        self.sort = SearchSort::Relevance;
        self.offset = 0;
        cx.notify();
    }

    /// 判断当前是否激活了任意非默认筛选条件。
    pub(crate) fn has_active_filters(&self) -> bool {
        self.game_version.is_some()
            || self.loader.is_some()
            || self.category.is_some()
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
        self.detail_seq = self.detail_seq.wrapping_add(1);
        if self.selected_project.is_some()
            || !self.selected_versions.is_empty()
            || self.detail_loading
        {
            self.selected_project = None;
            self.selected_versions.clear();
            self.expanded_version_groups.clear();
            self.dependency_plan = None;
            self.planned_version_id = None;
            self.detail_loading = false;
            cx.notify();
        }
    }
}

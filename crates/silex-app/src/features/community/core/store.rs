//! Modrinth 社区资源检索状态实体与筛选、详情、图标批处理状态管理。

pub(crate) mod cache;
mod detail;
mod icons;
pub(crate) mod l1_cache;
mod lifecycle;
mod state;

use gpui_kit::Context;
use silex_content::modrinth::{ProjectType, SearchQuery, SearchSort};
use tokio_util::sync::CancellationToken;

use crate::app::downloads::DownloadCategory;

pub(crate) use self::state::{CommunityDetailState, CommunitySearchState};
pub(in crate::features::community) use self::state::{
    CommunityIconCacheState, CommunityInstallState, CommunityPrefetchState,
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
    /// 检索词、筛选、分页与搜索结果子状态。
    pub search: CommunitySearchState,
    /// 项目详情、版本分组与前置依赖子状态。
    pub detail: CommunityDetailState,
    pub(in crate::features::community) install: CommunityInstallState,
    pub(in crate::features::community) icons: CommunityIconCacheState,
    pub(in crate::features::community) prefetch: CommunityPrefetchState,
    pub(in crate::features::community) last_error: Option<String>,
}

impl CommunityStoreState {
    /// 构造默认 Modrinth 状态实体。
    pub fn new() -> Self {
        Self::with_limit(20)
    }

    /// 构造指定单页条数（自动钳制在 `1..=100`）的 Modrinth 状态实体。
    pub fn with_limit(limit: u32) -> Self {
        Self {
            search: CommunitySearchState::with_limit(limit),
            detail: CommunityDetailState::new(),
            install: CommunityInstallState::new(),
            icons: CommunityIconCacheState::new(),
            prefetch: CommunityPrefetchState::new(),
            last_error: None,
        }
    }

    /// 取消进行中的搜索列表批量预热任务。
    pub(in crate::features::community) fn cancel_batch_prefetch(&mut self) {
        if let Some(prev) = self.prefetch.batch_cancel.take() {
            prev.cancel();
        }
    }

    /// 取消上一次搜索列表批量预热并创建新的取消令牌。
    pub(in crate::features::community) fn reset_batch_prefetch(&mut self) -> CancellationToken {
        self.cancel_batch_prefetch();
        let next = CancellationToken::new();
        self.prefetch.batch_cancel = Some(next.clone());
        next
    }

    /// 取消尚未触发的悬停防抖定时器（不取消已在途的悬停预取请求）。
    pub(in crate::features::community) fn cancel_hover_prefetch_debounce(&mut self) {
        if let Some(prev) = self.prefetch.hover_debounce_cancel.take() {
            prev.cancel();
        }
    }

    /// 重置悬停预取防抖定时器并创建新的取消令牌。
    pub(in crate::features::community) fn reset_hover_prefetch_debounce(
        &mut self,
    ) -> CancellationToken {
        self.cancel_hover_prefetch_debounce();
        let next = CancellationToken::new();
        self.prefetch.hover_debounce_cancel = Some(next.clone());
        next
    }

    /// 离开社区资源页时取消未完成的批量预热与悬停防抖定时器。
    pub(crate) fn cancel_prefetches(&mut self) {
        self.cancel_batch_prefetch();
        self.cancel_hover_prefetch_debounce();
    }

    /// 取消进行中的搜索请求、搜索图标预取批次与列表批量预热，并递增搜索代次。
    pub(in crate::features::community) fn cancel_search(&mut self) -> u64 {
        if let Some(prev) = self.search.cancel.take() {
            prev.cancel();
        }
        if let Some(prev) = self.icons.batch_cancel.take() {
            prev.cancel();
        }
        self.cancel_prefetches();
        self.search.seq = self.search.seq.wrapping_add(1);
        self.search.seq
    }

    /// 取消进行中的项目详情请求与详情图标预取批次，并递增详情代次。
    pub(in crate::features::community) fn cancel_detail(&mut self) -> u64 {
        if let Some(prev) = self.detail.cancel.take() {
            prev.cancel();
        }
        if let Some(prev) = self.icons.detail_cancel.take() {
            prev.cancel();
        }
        self.detail.seq = self.detail.seq.wrapping_add(1);
        self.detail.seq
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
        self.search.project_type = project_type;
        self.install.target_instance_id = Some(instance_id);
        self.install.target_world_folder = None;
        self.search.game_version = Some(mc_version).filter(|s| !s.trim().is_empty());
        self.search.loader = if matches!(project_type, ProjectType::Mod | ProjectType::Modpack) {
            loader
        } else {
            None
        };
        self.search.categories.clear();
        self.search.offset = 0;
        self.search.total_hits = 0;
        self.search.hits.clear();
        self.search.searching = false;
        self.reset_detail_fields();
        self.last_error = None;
        self.search.filter_sync_seq = self.search.filter_sync_seq.wrapping_add(1);
        cx.notify();
    }

    /// 根据当前筛选状态构建强类型 [`SearchQuery`]。
    pub fn build_search_query(&self) -> SearchQuery {
        let trimmed = self.search.query.trim();
        let query = if trimmed.is_empty() {
            None
        } else {
            Some(trimmed.to_owned())
        };
        let game_versions = self
            .search
            .game_version
            .as_deref()
            .map(str::trim)
            .filter(|v| !v.is_empty())
            .map(str::to_owned)
            .into_iter()
            .collect();
        let loaders = self
            .search
            .loader
            .as_deref()
            .map(str::trim)
            .filter(|v| !v.is_empty())
            .map(str::to_owned)
            .into_iter()
            .collect();
        let categories = self
            .search
            .categories
            .iter()
            .map(|c| c.trim())
            .filter(|c| !c.is_empty())
            .map(str::to_owned)
            .collect();

        SearchQuery {
            query,
            project_type: Some(self.search.project_type),
            game_versions,
            loaders,
            categories,
            extra_facets: Vec::new(),
            index: self.search.sort,
            offset: self.search.offset,
            limit: self.search.limit,
        }
    }

    /// 切换项目类型并立即清空旧结果、取消在途请求、重置详情态与筛选。
    pub(crate) fn set_project_type(&mut self, project_type: ProjectType, cx: &mut Context<Self>) {
        if self.search.project_type != project_type {
            self.cancel_search();
            self.cancel_detail();
            self.search.project_type = project_type;
            self.search.offset = 0;
            self.search.total_hits = 0;
            self.search.hits.clear();
            self.search.searching = false;
            self.search.loader = None;
            self.search.categories.clear();
            self.reset_detail_fields();
            self.last_error = None;
            cx.notify();
        }
    }

    /// 更新搜索关键词。
    pub(in crate::features::community) fn set_query(
        &mut self,
        query: String,
        cx: &mut Context<Self>,
    ) {
        if self.search.query != query {
            self.search.query = query;
            cx.notify();
        }
    }

    /// 设置 Minecraft 版本筛选并重置分页。
    pub(in crate::features::community) fn set_game_version(
        &mut self,
        ver: Option<String>,
        cx: &mut Context<Self>,
    ) {
        if self.search.game_version != ver {
            self.search.game_version = ver;
            self.search.offset = 0;
            self.detail.cached_groups = None;
            cx.notify();
        }
    }

    /// 设置加载器筛选并重置分页。
    pub(in crate::features::community) fn set_loader(
        &mut self,
        loader: Option<&str>,
        cx: &mut Context<Self>,
    ) {
        if self.search.loader.as_deref() != loader {
            self.search.loader = loader.map(str::to_owned);
            self.search.offset = 0;
            self.detail.cached_groups = None;
            cx.notify();
        }
    }

    /// 切换某个分类标签的选中态（支持多选）并重置分页。
    pub(in crate::features::community) fn toggle_category(
        &mut self,
        category: &str,
        cx: &mut Context<Self>,
    ) {
        if let Some(pos) = self.search.categories.iter().position(|c| c == category) {
            self.search.categories.remove(pos);
        } else {
            self.search.categories.push(category.to_owned());
        }
        self.search.offset = 0;
        cx.notify();
    }

    /// 清空已选分类标签并重置分页。
    pub(in crate::features::community) fn clear_categories(&mut self, cx: &mut Context<Self>) {
        if !self.search.categories.is_empty() {
            self.search.categories.clear();
            self.search.offset = 0;
            cx.notify();
        }
    }

    /// 设置排序方式并重置分页。
    pub(in crate::features::community) fn set_sort(
        &mut self,
        sort: SearchSort,
        cx: &mut Context<Self>,
    ) {
        if self.search.sort != sort {
            self.search.sort = sort;
            self.search.offset = 0;
            cx.notify();
        }
    }

    /// 清空全部筛选项并将排序与分页恢复默认。
    pub(in crate::features::community) fn clear_filters(&mut self, cx: &mut Context<Self>) {
        self.search.game_version = None;
        self.search.loader = None;
        self.search.categories.clear();
        self.search.sort = SearchSort::Relevance;
        self.search.offset = 0;
        self.detail.cached_groups = None;
        cx.notify();
    }

    /// 判断当前是否激活了任意非默认筛选条件。
    pub(in crate::features::community) fn has_active_filters(&self) -> bool {
        self.search.game_version.is_some()
            || self.search.loader.is_some()
            || !self.search.categories.is_empty()
            || self.search.sort != SearchSort::Relevance
    }
}

impl Default for CommunityStoreState {
    fn default() -> Self {
        Self::new()
    }
}

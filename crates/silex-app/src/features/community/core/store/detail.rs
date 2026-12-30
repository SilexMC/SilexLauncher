//! Modrinth 社区状态实体的详情页分组展开、前置面板与目标实例状态方法。

use std::sync::Arc;

use gpui_kit::Context;
use silex_content::modrinth::ProjectType;

use crate::features::community::core::model::version_grouping::{
    CachedDetailGroups, build_cached_detail_groups,
};
use crate::features::community::core::store::{CommunityStoreState, DetailVersionFilter};

impl CommunityStoreState {
    /// 清空当前打开的项目详情、版本分组与前置依赖缓存字段。
    pub(in crate::features::community) fn reset_detail_fields(&mut self) {
        self.detail.selected_project = None;
        self.detail.selected_versions = Arc::from([]);
        self.detail.cached_groups = None;
        self.detail.dependency_projects.clear();
        self.detail.dep_in_flight.clear();
        Arc::make_mut(&mut self.detail.expanded_version_groups).clear();
        Arc::make_mut(&mut self.detail.dep_section_overrides).clear();
        self.detail.version_filter = DetailVersionFilter::All;
        self.install.dependency_plan = None;
        self.install.planned_version_id = None;
        self.detail.loading = false;
    }

    /// 基于当前 `selected_versions` 一次性重建并缓存详情页版本分组。
    pub(in crate::features::community) fn rebuild_detail_groups(
        &mut self,
        project_type: ProjectType,
        target_mc: Option<String>,
        target_loader: Option<String>,
    ) -> Arc<CachedDetailGroups> {
        let cached = Arc::new(build_cached_detail_groups(
            &self.detail.selected_versions,
            project_type,
            target_mc,
            target_loader,
        ));
        self.detail.cached_groups = Some(Arc::clone(&cached));
        cached
    }

    /// 写入预先构建好的详情页版本分组缓存（供渲染路径失配时同步回写）。
    pub(in crate::features::community) fn set_cached_detail_groups(
        &mut self,
        cached: Arc<CachedDetailGroups>,
    ) {
        self.detail.cached_groups = Some(cached);
    }

    /// 使已安装资源快照的实例绑定失效（供实例资源同步完成后触发重新扫描）。
    pub(in crate::features::community) fn invalidate_installed_snapshot(&mut self) {
        Arc::make_mut(&mut self.install.installed_snapshot).instance_id = None;
    }

    /// 选择目标安装实例，同步清空已选存档、分组缓存与过期依赖预检。
    pub(crate) fn set_target_instance(
        &mut self,
        instance_id: Option<String>,
        cx: &mut Context<Self>,
    ) {
        if self.install.target_instance_id != instance_id {
            self.install.target_instance_id = instance_id;
            self.install.target_world_folder = None;
            self.detail.cached_groups = None;
            self.install.dependency_plan = None;
            self.install.planned_version_id = None;
            cx.notify();
        }
    }

    /// 在列表页选择目标安装实例，并同步联动列表的游戏版本与加载器筛选。
    pub(in crate::features::community) fn select_target_instance_for_list(
        &mut self,
        instance_id: String,
        project_type: ProjectType,
        mc_version: &str,
        loader_slug: Option<&str>,
        cx: &mut Context<Self>,
    ) {
        self.set_target_instance(Some(instance_id), cx);
        self.search.game_version = Some(mc_version.trim().to_owned()).filter(|s| !s.is_empty());
        self.search.loader = if matches!(project_type, ProjectType::Mod | ProjectType::Modpack) {
            loader_slug.map(str::to_owned)
        } else {
            None
        };
        self.search.offset = 0;
        self.detail.cached_groups = None;
        self.search.filter_sync_seq = self.search.filter_sync_seq.wrapping_add(1);
        cx.notify();
    }

    /// 选择目标安装实例并按其游戏版本/加载器自动重排并展开首个推荐版本分组。
    pub(in crate::features::community) fn select_target_instance_and_regroup(
        &mut self,
        instance_id: String,
        project_type: ProjectType,
        mc_version: &str,
        loader_slug: Option<&str>,
        cx: &mut Context<Self>,
    ) {
        self.set_target_instance(Some(instance_id), cx);
        if !self.detail.selected_versions.is_empty() {
            let cached = self.rebuild_detail_groups(
                project_type,
                Some(mc_version.to_owned()),
                loader_slug.map(str::to_owned),
            );
            let auto_expand = cached.groups.first().map(|g| g.key.clone());
            self.set_expanded_single_group(auto_expand, cx);
        }
    }

    /// 选择数据包目标存档文件夹，清空过期依赖预检。
    pub(in crate::features::community) fn set_target_world(
        &mut self,
        world_folder: Option<String>,
        cx: &mut Context<Self>,
    ) {
        if self.install.target_world_folder != world_folder {
            self.install.target_world_folder = world_folder;
            self.install.dependency_plan = None;
            self.install.planned_version_id = None;
            cx.notify();
        }
    }

    /// 切换详情页顶部快速版本筛选条件。
    pub(in crate::features::community) fn set_detail_version_filter(
        &mut self,
        filter: DetailVersionFilter,
        cx: &mut Context<Self>,
    ) {
        if self.detail.version_filter != filter {
            self.detail.version_filter = filter;
            cx.notify();
        }
    }

    /// 查询分组内前置资源子面板当前是否处于展开状态。
    pub(in crate::features::community) fn is_dep_section_open(
        &self,
        key: &str,
        default_open: bool,
    ) -> bool {
        self.detail
            .dep_section_overrides
            .get(key)
            .copied()
            .unwrap_or(default_open)
    }

    /// 切换分组内前置资源子面板的展开/收起状态。
    pub(in crate::features::community) fn toggle_dep_section(
        &mut self,
        key: &str,
        default_open: bool,
        cx: &mut Context<Self>,
    ) {
        let cur = self.is_dep_section_open(key, default_open);
        Arc::make_mut(&mut self.detail.dep_section_overrides).insert(key.to_owned(), !cur);
        cx.notify();
    }

    /// 仅展开指定的版本分组键（用于切换目标实例时自动展开推荐组）。
    pub(in crate::features::community) fn set_expanded_single_group(
        &mut self,
        key: Option<String>,
        cx: &mut Context<Self>,
    ) {
        let expanded = Arc::make_mut(&mut self.detail.expanded_version_groups);
        expanded.clear();
        if let Some(k) = key {
            expanded.insert(k);
        }
        cx.notify();
    }

    /// 展开或折叠详情页中的某个 MC 版本分组，返回切换后是否处于展开状态。
    pub(in crate::features::community) fn toggle_version_group(
        &mut self,
        mc_version: &str,
        cx: &mut Context<Self>,
    ) -> bool {
        let groups = Arc::make_mut(&mut self.detail.expanded_version_groups);
        let expanded = if !groups.remove(mc_version) {
            groups.insert(mc_version.to_owned());
            true
        } else {
            false
        };
        cx.notify();
        expanded
    }

    /// 清除当前展示的前置依赖预检结果。
    pub(in crate::features::community) fn clear_dependency_plan(&mut self, cx: &mut Context<Self>) {
        if self.install.dependency_plan.is_some() || self.install.planned_version_id.is_some() {
            self.install.dependency_plan = None;
            self.install.planned_version_id = None;
            cx.notify();
        }
    }

    /// 关闭项目详情返回列表视图（同时取消在途详情拉取）。
    pub(crate) fn close_detail(&mut self, cx: &mut Context<Self>) {
        self.cancel_detail();
        if self.detail.selected_project.is_some()
            || !self.detail.selected_versions.is_empty()
            || self.detail.loading
        {
            self.reset_detail_fields();
            cx.notify();
        }
    }
}

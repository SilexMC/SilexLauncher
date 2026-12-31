//! 项目详情与版本列表状态写入、乐观首屏构造与目标实例解析辅助。

use std::borrow::Cow;
use std::sync::Arc;

use gpui_kit::{Context, Entity};
use silex_content::modrinth::{ProjectDetail, ProjectType, ProjectVersion, SearchHit};

use crate::features::community::CommunityStoreState;
use crate::features::community::core::model::target::instance_loader_slug;
use crate::features::instances::core::InstanceStoreState;

/// 写入项目详情与版本列表时的上下文与负载参数。
pub(in crate::features::community) struct ApplyProjectDetailParams<'a> {
    pub(in crate::features::community) instances: &'a Entity<InstanceStoreState>,
    pub(in crate::features::community) project_type: ProjectType,
    pub(in crate::features::community) preferred_mc: Option<Cow<'a, str>>,
    pub(in crate::features::community) preferred_loader: Option<Cow<'a, str>>,
    pub(in crate::features::community) detail: Arc<ProjectDetail>,
    pub(in crate::features::community) versions: Arc<[ProjectVersion]>,
    pub(in crate::features::community) preserve_expanded: bool,
}

fn resolve_detail_target(
    s: &CommunityStoreState,
    instances: &Entity<InstanceStoreState>,
    project_type: ProjectType,
    preferred_mc: Option<Cow<'_, str>>,
    preferred_loader: Option<Cow<'_, str>>,
    cx: &Context<CommunityStoreState>,
) -> (Option<String>, Option<String>) {
    if project_type == ProjectType::Modpack {
        return (
            preferred_mc.map(Cow::into_owned),
            preferred_loader.map(Cow::into_owned),
        );
    }
    let ver_store = instances.read(cx);
    let target_inst = s
        .install
        .target_instance_id
        .as_deref()
        .and_then(|id| ver_store.instances.iter().find(|i| i.manifest.id == id))
        .or_else(|| ver_store.active_instance());
    match target_inst {
        Some(inst) => (
            Some(inst.manifest.mc_version.clone()),
            instance_loader_slug(inst.manifest.loader.kind).map(str::to_owned),
        ),
        None => (
            preferred_mc.map(Cow::into_owned),
            preferred_loader.map(Cow::into_owned),
        ),
    }
}

/// 将项目详情与版本列表写入状态实体（使用当前搜索条件作为回退偏好，避免调用方预先克隆）。
pub(in crate::features::community) fn apply_project_detail_using_search_prefs(
    s: &mut CommunityStoreState,
    instances: &Entity<InstanceStoreState>,
    detail: Arc<ProjectDetail>,
    versions: Arc<[ProjectVersion]>,
    preserve_expanded: bool,
    cx: &mut Context<CommunityStoreState>,
) {
    let project_type = s.search.project_type;
    let (target_mc, target_loader) = resolve_detail_target(
        s,
        instances,
        project_type,
        s.search.game_version.as_deref().map(Cow::Borrowed),
        s.search.loader.as_deref().map(Cow::Borrowed),
        cx,
    );
    commit_detail_with_target(
        s,
        CommitDetailTarget {
            project_type,
            target_mc,
            target_loader,
            detail,
            versions,
            preserve_expanded,
        },
    );
}

/// 将项目详情与版本列表写入状态实体，一次性构建分组缓存并自动展开首个推荐分组。
pub(in crate::features::community) fn apply_project_detail_to_store(
    s: &mut CommunityStoreState,
    params: ApplyProjectDetailParams<'_>,
    cx: &mut Context<CommunityStoreState>,
) {
    let ApplyProjectDetailParams {
        instances,
        project_type,
        preferred_mc,
        preferred_loader,
        detail,
        versions,
        preserve_expanded,
    } = params;
    let (target_mc, target_loader) = resolve_detail_target(
        s,
        instances,
        project_type,
        preferred_mc,
        preferred_loader,
        cx,
    );
    commit_detail_with_target(
        s,
        CommitDetailTarget {
            project_type,
            target_mc,
            target_loader,
            detail,
            versions,
            preserve_expanded,
        },
    );
}

struct CommitDetailTarget {
    project_type: ProjectType,
    target_mc: Option<String>,
    target_loader: Option<String>,
    detail: Arc<ProjectDetail>,
    versions: Arc<[ProjectVersion]>,
    preserve_expanded: bool,
}

fn commit_detail_with_target(s: &mut CommunityStoreState, target: CommitDetailTarget) {
    let CommitDetailTarget {
        project_type,
        target_mc,
        target_loader,
        detail,
        versions,
        preserve_expanded,
    } = target;
    s.detail.selected_project = Some(detail);
    s.detail.selected_versions = versions;
    let cached = s.rebuild_detail_groups(project_type, target_mc, target_loader);

    if !preserve_expanded || s.detail.expanded_version_groups.is_empty() {
        let auto_expand = cached.groups.first().map(|g| g.key.clone());
        let expanded = Arc::make_mut(&mut s.detail.expanded_version_groups);
        expanded.clear();
        if let Some(key) = auto_expand {
            expanded.insert(key);
        }
    }
    s.last_error = None;
}

fn optimistic_detail_from_hit(hit: &SearchHit) -> ProjectDetail {
    let categories = if hit.display_categories.is_empty() {
        hit.categories.clone()
    } else {
        hit.display_categories.clone()
    };
    ProjectDetail {
        id: hit.project_id.clone(),
        slug: hit.slug.clone(),
        project_type: hit.project_type,
        title: hit.title.clone(),
        description: hit.description.clone(),
        categories,
        game_versions: hit.versions.clone(),
        downloads: hit.downloads,
        followers: hit.follows,
        icon_url: hit.icon_url.clone(),
        client_side: hit.client_side.clone(),
        server_side: hit.server_side.clone(),
        published: hit.date_created.clone(),
        updated: hit.date_modified.clone(),
        ..ProjectDetail::default()
    }
}

/// 从当前搜索结果或已缓存的前置依赖中查找可用于乐观首屏的项目摘要。
pub fn find_optimistic_detail(
    s: &CommunityStoreState,
    project_id: &str,
) -> Option<Arc<ProjectDetail>> {
    if let Some(hit) = s
        .search
        .hits
        .iter()
        .find(|h| h.project_id == project_id || h.slug == project_id)
    {
        return Some(Arc::new(optimistic_detail_from_hit(hit)));
    }
    s.detail
        .dependency_projects
        .get(project_id)
        .map(Arc::clone)
        .or_else(|| {
            s.detail
                .dependency_projects
                .values()
                .find(|dep| dep.id == project_id || dep.slug == project_id)
                .map(Arc::clone)
        })
}

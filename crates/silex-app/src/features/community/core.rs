//! 社区资源核心状态、异步动作、图标缓存与安装管线。

pub(crate) mod detail;
pub(crate) mod icons;
pub(crate) mod install;
pub(crate) mod installed;
pub(crate) mod model;
pub(crate) mod prefetch;
pub(crate) mod search;
pub(crate) mod store;

pub(crate) use self::installed::InstalledResourcesSnapshot;
pub(crate) use self::model::{
    FilterOption, PaginationInfo, VersionMcGroup, available_mc_versions, category_options_for,
    collapse_single_line, compute_pagination, format_compact_count, format_file_size,
    instance_loader_slug, is_release_mc_version, loader_options_for, mc_version_major_series,
    required_dependency_count, resolve_install_target,
};
#[cfg(test)]
pub(crate) use self::model::{build_install_target, group_versions_by_mc};
pub(crate) use self::store::{CommunityStoreState, DetailVersionFilter, category_to_project_type};

/// 社区异步动作聚合导出（保持调用方 `actions::*` 语义兼容）。
pub(crate) mod actions {
    pub(crate) use super::detail::{ensure_expanded_dependencies_loaded, open_project_detail};
    pub(crate) use super::prefetch::{cancel_hover_prefetch_debounce, schedule_hover_prefetch};
    pub(crate) use super::search::{search_page, search_projects, switch_project_type_and_search};
}

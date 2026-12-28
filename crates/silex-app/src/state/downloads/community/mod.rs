//! 社区资源检索、项目详情与依赖安装状态实体（当前接入 Modrinth，预留多源扩展口）。

pub(crate) mod actions;
pub(crate) mod facets;
pub(crate) mod format;
pub(crate) mod icons;
pub(crate) mod install;
pub(crate) mod installed;
pub(crate) mod store;
pub(crate) mod target;
pub(crate) mod version_grouping;

#[allow(unused_imports)]
pub(crate) use facets::{FilterOption, category_options_for, loader_options_for};
pub(crate) use format::{
    PaginationInfo, collapse_single_line, compute_pagination, format_compact_count,
    format_file_size,
};
pub(crate) use installed::InstalledResourcesSnapshot;
pub(crate) use store::{CommunityStoreState, DetailVersionFilter, category_to_project_type};
#[cfg(test)]
pub(crate) use target::build_install_target;
pub(crate) use target::{instance_loader_slug, resolve_install_target};
#[cfg(test)]
pub(crate) use version_grouping::group_versions_by_mc;
pub(crate) use version_grouping::{
    VersionMcGroup, available_mc_versions, is_release_mc_version, mc_version_major_series,
    required_dependency_count,
};

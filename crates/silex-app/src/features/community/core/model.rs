//! 社区资源筛选维度、格式化、安装目标解析与版本分组模型。

pub(crate) mod facets;
pub(crate) mod format;
pub(crate) mod target;
pub(crate) mod version_grouping;

#[allow(unused_imports)]
pub(crate) use facets::{FilterOption, category_options_for, loader_options_for};
pub(crate) use format::{
    PaginationInfo, collapse_single_line, compute_pagination, format_compact_count,
    format_file_size,
};
#[cfg(test)]
pub(crate) use target::build_install_target;
pub(crate) use target::{instance_loader_slug, resolve_install_target};
#[cfg(test)]
pub(crate) use version_grouping::group_versions_by_mc;
pub(crate) use version_grouping::{
    VersionMcGroup, available_mc_versions, is_release_mc_version, mc_version_major_series,
    required_dependency_count,
};

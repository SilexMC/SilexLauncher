//! 社区资源发现、详情、图标缓存与安装垂直切片。

pub(crate) mod core;
pub(crate) mod view;

use gpui_kit::{App, AppContext, Entity, Global};

pub(crate) use self::core::actions;
pub(crate) use self::core::{
    CommunityStoreState, DetailVersionFilter, FilterOption, InstalledResourcesSnapshot,
    PaginationInfo, VersionMcGroup, available_mc_versions, category_options_for,
    category_to_project_type, collapse_single_line, compute_pagination, format_compact_count,
    format_file_size, icons, install, instance_loader_slug, is_release_mc_version,
    loader_options_for, mc_version_major_series, required_dependency_count, resolve_install_target,
};
#[cfg(test)]
pub(crate) use self::core::{build_install_target, group_versions_by_mc};

/// 注册在 GPUI `Global` 中的社区资源状态实体句柄。
pub(crate) struct CommunityStoreGlobal {
    pub(crate) store: Entity<CommunityStoreState>,
}

impl Global for CommunityStoreGlobal {}

impl CommunityStoreGlobal {
    /// 初始化全局社区资源状态实体并注册至 GPUI `Global`。
    pub(crate) fn init(cx: &mut App) {
        let store = cx.new(|_| CommunityStoreState::new());
        cx.set_global(Self { store });
    }

    /// 获取共享 `Entity<CommunityStoreState>` 克隆。
    pub(crate) fn entity(cx: &App) -> Entity<CommunityStoreState> {
        cx.global::<Self>().store.clone()
    }
}

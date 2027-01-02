//! 实例内容与 XMCL 式全局资源库状态实体。

use gpui_kit::{App, Context};
use silex_content::modpack::ExportContentProbe;
use silex_content::modrinth::{ProjectVersion, ResourceUpdateCandidate, UpdateDependencyPlan};
use silex_content::store::{
    GcReport, IndexedBlob, InstanceResourceView, InstanceSnapshot, LibraryStorageStats,
    ResourceKind, SyncInstanceReport,
};

use crate::ui::icon_cache::{ICON_LRU_CAPACITY, IconLruCache};

/// 实例内容「切换版本」模态弹窗状态。
#[derive(Debug, Clone)]
pub(in crate::features::instances) struct VersionSwitchModalState {
    /// 目标实例稳定 ID。
    pub(in crate::features::instances) instance_id: String,
    /// 实例 Minecraft 版本（用于副标题与过滤）。
    pub(in crate::features::instances) mc_version: String,
    /// 展示用项目名称。
    pub(in crate::features::instances) display_name: String,
    /// 当前被切换的实例资源视图。
    pub(in crate::features::instances) view: InstanceResourceView,
    /// 当前已安装对应的 Modrinth 版本 ID（用于高亮与「当前」标记）。
    pub(in crate::features::instances) current_version_id: Option<String>,
    /// 该项目在当前 MC 版本与加载器下的可选版本列表。
    pub(in crate::features::instances) versions: Vec<ProjectVersion>,
    /// 用户当前在弹窗中选中的版本在 `versions` 中的下标。
    pub(in crate::features::instances) selected_index: Option<usize>,
    /// 是否正在拉取版本列表。
    pub(in crate::features::instances) loading: bool,
    /// 是否正在执行写时复制版本切换。
    pub(in crate::features::instances) switching: bool,
    /// 拉取或切换失败时的错误信息。
    pub(in crate::features::instances) error: Option<String>,
}

/// 内容标签页筛选分类。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ResourceFilterKind {
    /// 全部类型。
    #[default]
    All,
    /// 模组（`mods/`）。
    Mod,
    /// 资源包（`resourcepacks/`）。
    ResourcePack,
    /// 光影包（`shaderpacks/`）。
    ShaderPack,
}

impl ResourceFilterKind {
    /// 判断指定资源类别是否匹配当前筛选器。
    pub(in crate::features::instances) const fn matches(self, kind: ResourceKind) -> bool {
        match self {
            Self::All => true,
            Self::Mod => matches!(kind, ResourceKind::Mod),
            Self::ResourcePack => matches!(kind, ResourceKind::ResourcePack),
            Self::ShaderPack => matches!(kind, ResourceKind::ShaderPack),
        }
    }
}

/// 当前实例已纳管资源列表、筛选条件与同步状态。
#[derive(Default)]
pub struct InstanceResourcesState {
    /// 当前正在查看/同步的实例稳定 ID。
    pub(crate) active_instance_id: Option<String>,
    /// 当前实例已纳管的资源视图列表。
    pub items: Vec<InstanceResourceView>,
    /// 当前实例导出附加内容探测结果（TaCZ 枪包数、`servers.dat` 存在性）。
    pub(crate) export_probe: ExportContentProbe,
    /// 内容分类筛选。
    pub filter: ResourceFilterKind,
    /// 内容关键词搜索。
    pub search_query: String,
    /// 是否正在同步与自动纳管。
    pub(crate) syncing: bool,
    /// 最近一次自动纳管报告。
    pub(in crate::features::instances) last_sync_report: Option<SyncInstanceReport>,
}

/// 全局 CAS 资源库检索、图标缓存与磁盘占用统计状态。
pub(crate) struct ResourceLibraryState {
    /// 全局资源库搜索结果（供一键复用抽屉展示）。
    pub(in crate::features::instances) global_blobs: Vec<IndexedBlob>,
    /// 归档内嵌图标有界 L1 LRU 缓存（键为 `sha256`，自动维护 GPUI 图片资产引用计数）。
    pub(in crate::features::instances) icon_cache: IconLruCache,
    /// 图标缓存代次（每次清空缓存递增，供视图入页时检测并自愈重载）。
    pub(in crate::features::instances) icon_cache_epoch: u64,
    /// 当前正在异步重载图标的缓存代次（防止同一代次重复派发读盘任务）。
    pub(in crate::features::instances) icon_reload_in_flight_epoch: Option<u64>,
    /// 是否展开全局资源库一键复用抽屉。
    pub(in crate::features::instances) drawer_open: bool,
    /// 全局资源库抽屉关键词搜索。
    pub(in crate::features::instances) search_query: String,
    /// 是否正在检索全局资源库。
    pub(in crate::features::instances) loading: bool,
    /// 全局资源库磁盘占用与孤儿统计。
    pub(crate) stats: Option<LibraryStorageStats>,
    /// 是否正在刷新全局资源库统计。
    pub(crate) stats_loading: bool,
}

impl Default for ResourceLibraryState {
    fn default() -> Self {
        Self {
            global_blobs: Vec::new(),
            icon_cache: IconLruCache::new(ICON_LRU_CAPACITY),
            icon_cache_epoch: 0,
            icon_reload_in_flight_epoch: None,
            drawer_open: false,
            search_query: String::new(),
            loading: false,
            stats: None,
            stats_loading: false,
        }
    }
}

/// Modrinth 更新检测、写时复制更新执行与版本切换弹窗状态。
#[derive(Default)]
pub(in crate::features::instances) struct ResourceUpdatesState {
    /// 当前实例检测到可更新的 Modrinth 资源候选。
    pub(in crate::features::instances) candidates: Vec<ResourceUpdateCandidate>,
    /// 当前批量更新候选的必需前置依赖预检计划。
    pub(in crate::features::instances) dep_plan: Option<UpdateDependencyPlan>,
    /// 是否正在检查 Modrinth 更新。
    pub(in crate::features::instances) checking: bool,
    /// 是否正在执行批量写时复制更新。
    pub(in crate::features::instances) updating: bool,
    /// 当前正在执行单项更新的资源相对路径。
    pub(in crate::features::instances) updating_single_path: Option<String>,
    /// 「切换版本」模态弹窗状态（`None` 表示关闭）。
    pub(in crate::features::instances) version_switch: Option<VersionSwitchModalState>,
}

/// 实例快照回滚、孤儿垃圾回收与最近错误信息状态。
#[derive(Default)]
pub(crate) struct ResourceMaintenanceState {
    /// 当前实例可用的历史快照列表（最新在前，默认最多 3 份）。
    pub(in crate::features::instances) snapshots: Vec<InstanceSnapshot>,
    /// 是否展开实例快照回滚面板。
    pub(in crate::features::instances) snapshots_drawer_open: bool,
    /// 是否正在执行实例快照回滚。
    pub(in crate::features::instances) rolling_back: bool,
    /// 是否正在执行孤儿资源垃圾回收。
    pub(crate) gc_running: bool,
    /// 最近一次垃圾回收报告。
    pub(in crate::features::instances) last_gc_report: Option<GcReport>,
    /// 最近一次错误信息。
    pub(in crate::features::instances) last_error: Option<String>,
}

/// 实例资源与全局 CAS 资源库状态实体。
pub struct ResourcesStoreState {
    /// 当前实例已纳管资源列表、筛选条件与同步状态。
    pub active: InstanceResourcesState,
    /// 全局 CAS 资源库检索、图标缓存与磁盘占用统计状态。
    pub(crate) library: ResourceLibraryState,
    /// Modrinth 更新检测、写时复制更新执行与版本切换弹窗状态。
    pub(in crate::features::instances) updates: ResourceUpdatesState,
    /// 实例快照回滚、孤儿垃圾回收与最近错误信息状态。
    pub(crate) maintenance: ResourceMaintenanceState,
}

impl ResourcesStoreState {
    /// 构造默认资源库状态。
    pub fn new() -> Self {
        Self {
            active: InstanceResourcesState::default(),
            library: ResourceLibraryState::default(),
            updates: ResourceUpdatesState::default(),
            maintenance: ResourceMaintenanceState::default(),
        }
    }

    /// 清空实例归档内嵌图标缓存并释放全部已登记 GPUI 图片资产。
    pub(crate) fn clear_icon_cache(&mut self, cx: &mut App) {
        self.library.icon_cache.clear_with_cx(cx);
        self.library.icon_cache_epoch = self.library.icon_cache_epoch.wrapping_add(1);
        self.library.icon_reload_in_flight_epoch = None;
    }

    /// 关闭「切换版本」弹窗。
    pub(in crate::features::instances) fn close_version_switch(&mut self, cx: &mut Context<Self>) {
        if self.updates.version_switch.is_some() {
            self.updates.version_switch = None;
            cx.notify();
        }
    }

    /// 在「切换版本」弹窗中按列表下标选择目标版本。
    pub(in crate::features::instances) fn select_switch_version_by_index(
        &mut self,
        idx: usize,
        cx: &mut Context<Self>,
    ) {
        if let Some(modal) = &mut self.updates.version_switch
            && idx < modal.versions.len()
        {
            modal.selected_index = Some(idx);
            cx.notify();
        }
    }

    /// 返回按分类与关键词过滤后的实例资源视图列表。
    pub fn filtered_items(&self) -> Vec<&InstanceResourceView> {
        let kw = self.active.search_query.trim().to_ascii_lowercase();
        self.active
            .items
            .iter()
            .filter(|view| {
                if !self.active.filter.matches(view.reference.kind) {
                    return false;
                }
                if kw.is_empty() {
                    return true;
                }
                let path_hit = view
                    .reference
                    .relative_path
                    .to_ascii_lowercase()
                    .contains(&kw);
                let meta_hit = view.blob.as_ref().is_some_and(|blob| {
                    blob.metadata.name.to_ascii_lowercase().contains(&kw)
                        || blob
                            .metadata
                            .id
                            .as_deref()
                            .is_some_and(|id| id.to_ascii_lowercase().contains(&kw))
                        || blob
                            .metadata
                            .authors
                            .iter()
                            .any(|a| a.to_ascii_lowercase().contains(&kw))
                });
                path_hit || meta_hit
            })
            .collect()
    }

    /// 切换内容分类筛选。
    pub(in crate::features::instances) fn set_filter(
        &mut self,
        filter: ResourceFilterKind,
        cx: &mut Context<Self>,
    ) {
        if self.active.filter != filter {
            self.active.filter = filter;
            cx.notify();
        }
    }

    /// 更新内容关键词搜索。
    pub(in crate::features::instances) fn set_search(
        &mut self,
        query: impl Into<String>,
        cx: &mut Context<Self>,
    ) {
        let next = query.into();
        if self.active.search_query != next {
            self.active.search_query = next;
            cx.notify();
        }
    }

    /// 切换全局资源库复用抽屉展开状态。
    pub(in crate::features::instances) fn toggle_library_drawer(&mut self, cx: &mut Context<Self>) {
        self.library.drawer_open = !self.library.drawer_open;
        cx.notify();
    }

    /// 显式设置全局资源库复用抽屉展开状态。
    pub(in crate::features::instances) fn set_library_drawer(
        &mut self,
        open: bool,
        cx: &mut Context<Self>,
    ) {
        if self.library.drawer_open != open {
            self.library.drawer_open = open;
            cx.notify();
        }
    }

    /// 切换实例快照回滚面板展开状态。
    pub(in crate::features::instances) fn toggle_snapshots_drawer(
        &mut self,
        cx: &mut Context<Self>,
    ) {
        self.maintenance.snapshots_drawer_open = !self.maintenance.snapshots_drawer_open;
        cx.notify();
    }

    /// 显式设置实例快照回滚面板展开状态。
    pub(in crate::features::instances) fn set_snapshots_drawer(
        &mut self,
        open: bool,
        cx: &mut Context<Self>,
    ) {
        if self.maintenance.snapshots_drawer_open != open {
            self.maintenance.snapshots_drawer_open = open;
            cx.notify();
        }
    }

    /// 更新全局资源库抽屉搜索词。
    pub(in crate::features::instances) fn set_library_search(
        &mut self,
        query: impl Into<String>,
        cx: &mut Context<Self>,
    ) {
        let next = query.into();
        if self.library.search_query != next {
            self.library.search_query = next;
            cx.notify();
        }
    }
}

impl Default for ResourcesStoreState {
    fn default() -> Self {
        Self::new()
    }
}

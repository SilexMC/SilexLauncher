//! 实例管理垂直切片（状态、资源库、世界存档、磁贴网格、四标签详情视图与导入导出面板）。

pub(crate) mod core;
mod detail;
mod drafts;
mod grid;
mod panels;
pub(crate) mod resources;
mod resources_view;
mod settings_tab;

use gpui_kit::{
    App, AppContext, Context, Entity, Global, IntoElement, Render, Subscription, Window,
};

use crate::infra::i18n::AppLocale;

pub(crate) use self::core::{InstanceStoreState, WorldsStoreState};
pub(in crate::features::instances) use self::drafts::{
    ExportFormDraft, ExportPanelState, ExternalDirProbeState, ImportFormDraft, ImportMode,
    ImportPanelState, SearchInputs, SettingsFormDraft, SettingsFormState,
};
pub(crate) use self::resources::ResourcesStoreState;
pub(in crate::features::instances) use crate::app::widgets::render_instance_avatar;

/// 注册在 GPUI `Global` 中的独立实例状态实体句柄。
pub(crate) struct InstanceStoreGlobal {
    pub(crate) store: Entity<InstanceStoreState>,
}

impl Global for InstanceStoreGlobal {}

impl InstanceStoreGlobal {
    /// 初始化全局实例状态实体并注册至 GPUI `Global`。
    pub(crate) fn init(cx: &mut App) {
        let store = cx.new(|_| InstanceStoreState::new());
        cx.set_global(Self { store });
    }

    /// 获取共享 `Entity<InstanceStoreState>` 克隆。
    pub(crate) fn entity(cx: &App) -> Entity<InstanceStoreState> {
        cx.global::<Self>().store.clone()
    }
}

/// 注册在 GPUI `Global` 中的实例内容与全局资源库状态实体句柄。
pub(crate) struct ResourcesStoreGlobal {
    pub(crate) store: Entity<ResourcesStoreState>,
}

impl Global for ResourcesStoreGlobal {}

impl ResourcesStoreGlobal {
    /// 初始化全局资源库状态实体并注册至 GPUI `Global`。
    pub(crate) fn init(cx: &mut App) {
        let store = cx.new(|_| ResourcesStoreState::new());
        cx.set_global(Self { store });
    }

    /// 获取共享 `Entity<ResourcesStoreState>` 克隆。
    pub(crate) fn entity(cx: &App) -> Entity<ResourcesStoreState> {
        cx.global::<Self>().store.clone()
    }
}

/// 注册在 GPUI `Global` 中的单人世界存档状态实体句柄。
pub(crate) struct WorldsStoreGlobal {
    pub(crate) store: Entity<WorldsStoreState>,
}

impl Global for WorldsStoreGlobal {}

impl WorldsStoreGlobal {
    /// 初始化全局世界存档状态实体并注册至 GPUI `Global`。
    pub(crate) fn init(cx: &mut App) {
        let store = cx.new(|_| WorldsStoreState::new());
        cx.set_global(Self { store });
    }

    /// 获取共享 `Entity<WorldsStoreState>` 克隆。
    pub(crate) fn entity(cx: &App) -> Entity<WorldsStoreState> {
        cx.global::<Self>().store.clone()
    }
}

/// 持有原生输入状态的实例管理页视图实体。
pub(crate) struct InstancesPage {
    pub(in crate::features::instances) search: SearchInputs,
    pub(in crate::features::instances) settings: SettingsFormState,
    pub(in crate::features::instances) import_panel: ImportPanelState,
    pub(in crate::features::instances) export_panel: ExportPanelState,
    pub(in crate::features::instances) last_content_icon_sync: Option<(String, u64, bool)>,
    pub(in crate::features::instances) last_locale: AppLocale,
    _subscriptions: Vec<Subscription>,
}

impl InstancesPage {
    /// 进入实例「内容」标签页或图标缓存代次变化时自动自愈刷新一次缺失图标，兜底任意非标准入页路径。
    fn sync_content_icons_if_needed(
        &mut self,
        inst_id: &str,
        tab: core::InstanceDetailTab,
        cx: &mut Context<Self>,
    ) {
        if tab != core::InstanceDetailTab::Content {
            self.last_content_icon_sync = None;
            return;
        }

        let action = {
            let res = ResourcesStoreGlobal::entity(cx).read(cx);
            if res.active.syncing {
                None
            } else if res.active.active_instance_id.as_deref() != Some(inst_id) {
                Some(None)
            } else {
                let key = (
                    inst_id.to_owned(),
                    res.library.icon_cache_epoch,
                    res.library.drawer_open,
                );
                if self.last_content_icon_sync.as_ref() != Some(&key) {
                    Some(Some(key))
                } else {
                    None
                }
            }
        };

        match action {
            Some(None) => {
                self.last_content_icon_sync = None;
                resources::actions::sync_and_load_instance(cx, inst_id.to_owned());
            }
            Some(Some(key)) => {
                self.last_content_icon_sync = Some(key);
                resources::actions::reload_active_icons(cx);
            }
            None => {}
        }
    }
}

impl Render for InstancesPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.sync_locale_placeholders(window, cx);
        self.sync_draft_if_needed(window, cx);

        let (editing, detail_tab) = {
            let store = InstanceStoreGlobal::entity(cx).read(cx);
            (store.editing_instance().cloned(), store.detail_tab)
        };

        if let Some(inst) = editing {
            self.sync_content_icons_if_needed(&inst.manifest.id, detail_tab, cx);
            self.sync_export_defaults_if_needed(&inst, cx);
            detail::render_instance_detail(self, &inst, cx).into_any_element()
        } else {
            self.last_content_icon_sync = None;
            grid::render_instance_grid(self, window, cx).into_any_element()
        }
    }
}

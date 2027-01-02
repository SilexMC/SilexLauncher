//! Modrinth 社区资源独立视图实体、订阅绑定、筛选交互与副作用同步。

use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::{AppContext, Context, Entity, ScrollHandle, Subscription, Window};
use rust_i18n::t;
use silex_content::modrinth::{ProjectType, SearchSort};

use crate::app::AppState;
use crate::app::downloads::DownloadStoreGlobal;
use crate::features::community::CommunityStoreGlobal;
use crate::features::community::core::CommunityStoreState;
use crate::features::community::core::actions as modrinth_actions;
use crate::features::community::core::installed::refresh_installed_snapshot;
use crate::features::instances::core::worlds as worlds_actions;
use crate::features::instances::{InstanceStoreGlobal, ResourcesStoreGlobal, WorldsStoreGlobal};
use crate::infra::i18n::AppLocale;

/// 社区筛选栏的互斥下拉弹层类型。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CommunityPopoverKind {
    /// Minecraft 游戏版本下拉弹层。
    McVersion = 0,
    /// 加载器下拉弹层。
    Loader = 1,
    /// 分类多选下拉弹层。
    Category = 2,
    /// 排序方式下拉弹层。
    Sort = 3,
}

/// 社区筛选栏互斥弹层开关与各自打开代次状态。
#[derive(Debug, Default)]
pub(crate) struct CommunityPopovers {
    active: Option<CommunityPopoverKind>,
    epochs: [u64; 4],
}

impl CommunityPopovers {
    pub(crate) fn is_open(&self, kind: CommunityPopoverKind) -> bool {
        self.active == Some(kind)
    }

    pub(crate) fn epoch(&self, kind: CommunityPopoverKind) -> u64 {
        self.epochs[kind as usize]
    }

    pub(crate) fn set_open(&mut self, kind: CommunityPopoverKind, open: bool) {
        if open {
            if self.active != Some(kind) {
                self.epochs[kind as usize] = self.epochs[kind as usize].wrapping_add(1);
            }
            self.active = Some(kind);
        } else if self.active == Some(kind) {
            self.active = None;
        }
    }

    pub(crate) fn close(&mut self, kind: CommunityPopoverKind) {
        if self.active == Some(kind) {
            self.active = None;
        }
    }

    pub(crate) fn close_all(&mut self) {
        self.active = None;
    }
}

/// 独立持有社区检索输入、筛选弹层、整合包名称输入与滚动状态的 GPUI 视图实体。
pub(crate) struct CommunityView {
    pub(crate) community_search_input: Entity<InputState>,
    pub(crate) community_mc_input: Entity<InputState>,
    pub(crate) popovers: CommunityPopovers,
    pub(crate) community_scroll_handle: ScrollHandle,
    pub(crate) modpack_name_input: Entity<InputState>,
    filter_synced_project_type: Option<ProjectType>,
    last_community_scroll_key: Option<(ProjectType, u32, u32, u64)>,
    last_icon_sync_key: Option<(u64, ProjectType, bool, u64)>,
    last_filter_sync_seq: u64,
    last_modpack_project_id: Option<String>,
    last_locale: AppLocale,
    _subscriptions: Vec<Subscription>,
}

impl CommunityView {
    /// 构造社区资源视图实体并订阅下载队列、社区、实例与世界存档状态更新。
    pub(crate) fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let community_search_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder(t!("downloads.community_search").to_string())
        });
        let community_mc_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(t!("downloads.community_mc_placeholder").to_string())
        });
        let modpack_name_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(t!("downloads.modpack_instance_name").to_string())
        });

        let downloads = DownloadStoreGlobal::entity(cx);
        let versions = InstanceStoreGlobal::entity(cx);
        let modrinth = CommunityStoreGlobal::entity(cx);
        let worlds = WorldsStoreGlobal::entity(cx);
        let resources = ResourcesStoreGlobal::entity(cx);

        let dl_sub = cx.observe(&downloads, |_, _, cx| cx.notify());
        let ver_sub = cx.observe(&versions, |_, _, cx| cx.notify());
        let mr_sub = cx.observe(&modrinth, |_, _, cx| cx.notify());
        let worlds_sub = cx.observe(&worlds, |_, _, cx| cx.notify());
        let res_sub = cx.observe(&resources, |_, res, cx| {
            let should_invalidate = {
                let state = res.read(cx);
                if state.active.syncing {
                    false
                } else if let Some(inst_id) = state.active.active_instance_id.as_deref() {
                    CommunityStoreGlobal::entity(cx)
                        .read(cx)
                        .install
                        .installed_snapshot
                        .instance_id
                        .as_deref()
                        == Some(inst_id)
                } else {
                    false
                }
            };
            if should_invalidate {
                let mr = CommunityStoreGlobal::entity(cx);
                mr.update(cx, |s, cx| {
                    s.invalidate_installed_snapshot();
                    cx.notify();
                });
            }
        });

        let community_search_sub = cx.subscribe(
            &community_search_input,
            |_, input, event: &InputEvent, cx| match event {
                InputEvent::Change => {
                    let query = input.read(cx).value().to_string();
                    let mr = CommunityStoreGlobal::entity(cx);
                    mr.update(cx, |s, cx| s.set_query(query, cx));
                }
                InputEvent::PressEnter { .. } => {
                    modrinth_actions::search_projects(cx, true);
                }
                InputEvent::Focus | InputEvent::Blur => {}
            },
        );
        let community_mc_sub = cx.subscribe(
            &community_mc_input,
            |this, input, event: &InputEvent, cx| match event {
                InputEvent::PressEnter { .. } | InputEvent::Blur => {
                    let raw = input.read(cx).value().trim().to_owned();
                    let next = if raw.is_empty() { None } else { Some(raw) };
                    let changed = CommunityStoreGlobal::entity(cx)
                        .read(cx)
                        .search
                        .game_version
                        .as_deref()
                        != next.as_deref();
                    if matches!(event, InputEvent::PressEnter { .. }) {
                        this.popovers.close(CommunityPopoverKind::McVersion);
                    }
                    if changed {
                        let mr = CommunityStoreGlobal::entity(cx);
                        mr.update(cx, |s, cx| s.set_game_version(next, cx));
                        modrinth_actions::search_projects(cx, true);
                    } else if matches!(event, InputEvent::PressEnter { .. }) {
                        modrinth_actions::search_projects(cx, true);
                    }
                }
                InputEvent::Change | InputEvent::Focus => {}
            },
        );

        Self {
            community_search_input,
            community_mc_input,
            popovers: CommunityPopovers::default(),
            community_scroll_handle: ScrollHandle::new(),
            modpack_name_input,
            filter_synced_project_type: Some(ProjectType::Mod),
            last_community_scroll_key: None,
            last_icon_sync_key: None,
            last_filter_sync_seq: 0,
            last_modpack_project_id: None,
            last_locale: cx.global::<AppState>().locale,
            _subscriptions: vec![
                dl_sub,
                ver_sub,
                mr_sub,
                worlds_sub,
                res_sub,
                community_search_sub,
                community_mc_sub,
            ],
        }
    }

    /// 切换某个分类标签的选中状态（多选，不关闭弹层）并立即触发搜索。
    pub(crate) fn toggle_community_category(&mut self, category: &str, cx: &mut Context<Self>) {
        let mr = CommunityStoreGlobal::entity(cx);
        mr.update(cx, |s, cx| s.toggle_category(category, cx));
        modrinth_actions::search_projects(cx, true);
        cx.notify();
    }

    /// 清空已选分类标签并触发搜索。
    pub(crate) fn clear_community_categories(&mut self, cx: &mut Context<Self>) {
        self.popovers.close(CommunityPopoverKind::Category);
        let mr = CommunityStoreGlobal::entity(cx);
        mr.update(cx, CommunityStoreState::clear_categories);
        modrinth_actions::search_projects(cx, true);
        cx.notify();
    }

    /// 选中或清空游戏版本筛选，同步输入框文本、关闭下拉面板并触发搜索。
    pub(crate) fn apply_community_mc_version(
        &mut self,
        version: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let display = version.clone().unwrap_or_default();
        self.community_mc_input
            .update(cx, |inp, cx| inp.set_value(display, window, cx));
        self.popovers.close(CommunityPopoverKind::McVersion);
        let mr = CommunityStoreGlobal::entity(cx);
        mr.update(cx, |s, cx| s.set_game_version(version, cx));
        modrinth_actions::search_projects(cx, true);
        cx.notify();
    }

    /// 选中或清空加载器筛选，关闭弹出列表并立即触发搜索。
    pub(crate) fn apply_community_loader(&mut self, loader: Option<&str>, cx: &mut Context<Self>) {
        self.popovers.close(CommunityPopoverKind::Loader);
        let mr = CommunityStoreGlobal::entity(cx);
        mr.update(cx, |s, cx| s.set_loader(loader, cx));
        modrinth_actions::search_projects(cx, true);
        cx.notify();
    }

    /// 选中排序方式，关闭弹出列表并立即触发搜索。
    pub(crate) fn apply_community_sort(&mut self, sort: SearchSort, cx: &mut Context<Self>) {
        self.popovers.close(CommunityPopoverKind::Sort);
        let mr = CommunityStoreGlobal::entity(cx);
        mr.update(cx, |s, cx| s.set_sort(sort, cx));
        modrinth_actions::search_projects(cx, true);
        cx.notify();
    }

    /// 一键清空所有社区资源筛选条件并同步重置全部弹出层与版本输入框。
    pub(crate) fn clear_community_filters(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.community_mc_input
            .update(cx, |inp, cx| inp.set_value(String::new(), window, cx));
        self.popovers.close_all();
        let mr = CommunityStoreGlobal::entity(cx);
        mr.update(cx, CommunityStoreState::clear_filters);
        modrinth_actions::search_projects(cx, true);
        cx.notify();
    }

    /// 当界面语言热切换时，同步刷新社区输入框的 placeholder 文本。
    pub(super) fn sync_locale_placeholders(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let locale = cx.global::<AppState>().locale;
        if self.last_locale == locale {
            return;
        }
        self.last_locale = locale;
        for (input, text) in [
            (
                &self.community_search_input,
                t!("downloads.community_search").to_string(),
            ),
            (
                &self.community_mc_input,
                t!("downloads.community_mc_placeholder").to_string(),
            ),
            (
                &self.modpack_name_input,
                t!("downloads.modpack_instance_name").to_string(),
            ),
        ] {
            input.update(cx, |s, cx| s.set_placeholder(text, window, cx));
        }
    }

    /// 同步社区资源分类切换、筛选预设与整合包/数据包关联副作用。
    pub(super) fn sync_community_side_effects(
        &mut self,
        project_type: ProjectType,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (
            needs_search,
            modpack_sync,
            datapack_world_inst,
            installed_refresh_inst,
            filter_sync_seq,
            synced_mc,
            scroll_key,
            icon_sync_key,
        ) = {
            let mr = CommunityStoreGlobal::entity(cx).read(cx);
            let ver = InstanceStoreGlobal::entity(cx).read(cx);
            let ws = WorldsStoreGlobal::entity(cx).read(cx);

            let needs_search =
                mr.search.loaded_project_type != Some(project_type) && !mr.search.searching;
            let is_detail = mr.detail.selected_project.is_some();
            let icon_sync_key =
                (!needs_search && !mr.search.searching && !mr.detail.loading).then(|| {
                    let active_seq = if is_detail {
                        mr.detail.seq
                    } else {
                        mr.search.seq
                    };
                    (mr.icons.cache_epoch, project_type, is_detail, active_seq)
                });
            // 仅在整合包选中项实际变更时提取 (id, title)，避免常规帧克隆
            let modpack_sync = if project_type == ProjectType::Modpack {
                match mr.detail.selected_project.as_ref() {
                    Some(p) if self.last_modpack_project_id.as_deref() != Some(p.id.as_str()) => {
                        Some(Some((p.id.clone(), p.title.clone())))
                    }
                    Some(_) => None,
                    None => self.last_modpack_project_id.is_some().then_some(None),
                }
            } else {
                self.last_modpack_project_id.is_some().then_some(None)
            };
            let effective_target_id: Option<&str> = mr
                .install
                .target_instance_id
                .as_deref()
                .filter(|id| ver.instances.iter().any(|i| i.manifest.id == *id))
                .or_else(|| ver.active_instance().map(|i| i.manifest.id.as_str()));
            let dp_inst = if project_type == ProjectType::DataPack {
                effective_target_id
                    .filter(|id| !ws.loading && ws.active_instance_id.as_deref() != Some(*id))
                    .map(str::to_owned)
            } else {
                None
            };
            let installed_inst = if project_type != ProjectType::Modpack
                && !mr.install.installed_loading
            {
                effective_target_id
                    .filter(|id| mr.install.installed_snapshot.instance_id.as_deref() != Some(*id))
                    .map(str::to_owned)
            } else {
                None
            };
            let synced_mc = (self.last_filter_sync_seq != mr.search.filter_sync_seq)
                .then(|| mr.search.game_version.clone())
                .flatten();
            (
                needs_search,
                modpack_sync,
                dp_inst,
                installed_inst,
                mr.search.filter_sync_seq,
                synced_mc,
                (
                    project_type,
                    mr.search.offset,
                    mr.search.limit,
                    mr.search.seq,
                ),
                icon_sync_key,
            )
        };

        if self.last_community_scroll_key != Some(scroll_key) {
            self.last_community_scroll_key = Some(scroll_key);
            self.community_scroll_handle
                .set_offset(gpui_kit::point(gpui_kit::px(0.0), gpui_kit::px(0.0)));
        }

        let type_changed = self.filter_synced_project_type != Some(project_type);
        let filter_preset_changed = self.last_filter_sync_seq != filter_sync_seq;

        if type_changed || filter_preset_changed {
            if filter_preset_changed {
                let mc_text = synced_mc.unwrap_or_default();
                self.community_mc_input
                    .update(cx, |inp, cx| inp.set_value(mc_text, window, cx));
                self.last_filter_sync_seq = filter_sync_seq;
            }
            self.popovers.close_all();
            self.filter_synced_project_type = Some(project_type);
        }

        if needs_search {
            self.last_icon_sync_key = None;
            modrinth_actions::switch_project_type_and_search(cx, project_type);
        } else if let Some(key) = icon_sync_key
            && self.last_icon_sync_key != Some(key)
        {
            self.last_icon_sync_key = Some(key);
            crate::features::community::icons::prefetch_current_community_icons(cx);
        }
        if let Some(next_modpack) = modpack_sync {
            if let Some((pid, title)) = next_modpack {
                self.modpack_name_input
                    .update(cx, |inp, cx| inp.set_value(title, window, cx));
                self.last_modpack_project_id = Some(pid);
            } else {
                self.last_modpack_project_id = None;
            }
        }
        if let Some(inst_id) = datapack_world_inst {
            worlds_actions::refresh_instance_worlds(cx, inst_id);
        }
        if let Some(inst_id) = installed_refresh_inst {
            refresh_installed_snapshot(cx, inst_id);
        }
    }
}

//! 下载中心视图实体初始化、订阅绑定与社区筛选副作用同步。

use gpui_kit::component::IndexPath;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::select::{SearchableVec, SelectEvent, SelectState};
use gpui_kit::{AppContext, Context, SharedString, Window};
use rust_i18n::t;
use silex_content::modrinth::{ProjectType, SearchSort};

use crate::pages::downloads::{
    COMMUNITY_SORT_OPTIONS, DownloadsPage, ManifestAccordions, build_filter_select_items,
    build_sort_select_items,
};
use crate::state::AppState;
use crate::state::downloads::community::{actions as modrinth_actions, loader_options_for};
use crate::state::instances::worlds as worlds_actions;

impl DownloadsPage {
    /// 构造下载中心视图实体并订阅下载、实例、Modrinth 与世界存档状态更新。
    pub(crate) fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let search_input = cx
            .new(|cx| InputState::new(window, cx).placeholder(t!("downloads.search").to_string()));
        let instance_name_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder(t!("downloads.instance_name").to_string())
        });
        let community_search_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder(t!("downloads.community_search").to_string())
        });
        let community_mc_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(t!("downloads.community_mc_placeholder").to_string())
        });
        let community_loader_select = cx.new(|cx| {
            SelectState::new(
                SearchableVec::new(build_filter_select_items(loader_options_for(
                    ProjectType::Mod,
                ))),
                Some(IndexPath::new(0)),
                window,
                cx,
            )
        });
        let community_sort_select = cx.new(|cx| {
            SelectState::new(
                SearchableVec::new(build_sort_select_items()),
                Some(IndexPath::new(0)),
                window,
                cx,
            )
        });
        let modpack_name_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(t!("downloads.modpack_instance_name").to_string())
        });

        let (downloads, versions, modrinth, worlds) = {
            let app = cx.global::<AppState>();
            (
                app.downloads.clone(),
                app.instances.clone(),
                app.community.clone(),
                app.worlds.clone(),
            )
        };
        let dl_sub = cx.observe(&downloads, |_, _, cx| cx.notify());
        let ver_sub = cx.observe(&versions, |_, _, cx| cx.notify());
        let mr_sub = cx.observe(&modrinth, |_, _, cx| cx.notify());
        let worlds_sub = cx.observe(&worlds, |_, _, cx| cx.notify());

        let search_sub = cx.subscribe(&search_input, |_, input, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                let query = input.read(cx).value().to_string();
                let dl = cx.global::<AppState>().downloads.clone();
                dl.update(cx, |s, cx| s.set_search(query, cx));
            }
        });
        let community_search_sub = cx.subscribe(
            &community_search_input,
            |_, input, event: &InputEvent, cx| match event {
                InputEvent::Change => {
                    let query = input.read(cx).value().to_string();
                    let mr = cx.global::<AppState>().community.clone();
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
                    let current = cx
                        .global::<AppState>()
                        .community
                        .read(cx)
                        .game_version
                        .clone();
                    if matches!(event, InputEvent::PressEnter { .. }) {
                        this.mc_version_popover_open = false;
                    }
                    if next != current {
                        let mr = cx.global::<AppState>().community.clone();
                        mr.update(cx, |s, cx| s.set_game_version(next, cx));
                        modrinth_actions::search_projects(cx, true);
                    } else if matches!(event, InputEvent::PressEnter { .. }) {
                        modrinth_actions::search_projects(cx, true);
                    }
                }
                InputEvent::Change | InputEvent::Focus => {}
            },
        );
        let loader_sub = cx.subscribe(
            &community_loader_select,
            |_, sel, event: &SelectEvent<SearchableVec<SharedString>>, cx| {
                if matches!(event, SelectEvent::Confirm(_)) {
                    let idx = sel.read(cx).selected_index(cx).map(|p| p.row).unwrap_or(0);
                    let pt = cx.global::<AppState>().community.read(cx).project_type;
                    let next = if idx == 0 {
                        None
                    } else {
                        loader_options_for(pt)
                            .get(idx - 1)
                            .map(|opt| opt.value.to_owned())
                    };
                    let mr = cx.global::<AppState>().community.clone();
                    mr.update(cx, |s, cx| s.set_loader(next, cx));
                    modrinth_actions::search_projects(cx, true);
                }
            },
        );
        let sort_sub = cx.subscribe(
            &community_sort_select,
            |_, sel, event: &SelectEvent<SearchableVec<SharedString>>, cx| {
                if matches!(event, SelectEvent::Confirm(_)) {
                    let idx = sel.read(cx).selected_index(cx).map(|p| p.row).unwrap_or(0);
                    let next = COMMUNITY_SORT_OPTIONS
                        .get(idx)
                        .map(|(s, _)| *s)
                        .unwrap_or(SearchSort::Relevance);
                    let mr = cx.global::<AppState>().community.clone();
                    mr.update(cx, |s, cx| s.set_sort(next, cx));
                    modrinth_actions::search_projects(cx, true);
                }
            },
        );

        Self {
            search_input,
            instance_name_input,
            community_search_input,
            community_mc_input,
            mc_version_popover_open: false,
            mc_version_popover_epoch: 0,
            category_popover_open: false,
            category_popover_epoch: 0,
            community_loader_select,
            community_sort_select,
            modpack_name_input,
            accordions: ManifestAccordions::default(),
            filter_synced_project_type: Some(ProjectType::Mod),
            last_filter_sync_seq: 0,
            last_selected_version: None,
            last_modpack_project_id: None,
            manifest_requested: false,
            _subscriptions: vec![
                dl_sub,
                ver_sub,
                mr_sub,
                worlds_sub,
                search_sub,
                community_search_sub,
                community_mc_sub,
                loader_sub,
                sort_sub,
            ],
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
            selected_modpack,
            datapack_world_inst,
            filter_sync_seq,
            synced_mc,
            synced_loader,
        ) = {
            let app = cx.global::<AppState>();
            let mr = app.community.read(cx);
            let ver = app.instances.read(cx);
            let ws = app.worlds.read(cx);

            let needs_search = mr.loaded_project_type != Some(project_type) && !mr.searching;
            let modpack_info = if project_type == ProjectType::Modpack {
                mr.selected_project
                    .as_ref()
                    .map(|p| (p.id.clone(), p.title.clone()))
            } else {
                None
            };
            let dp_inst = if project_type == ProjectType::DataPack && mr.selected_project.is_some()
            {
                let target_id = mr
                    .target_instance_id
                    .clone()
                    .or_else(|| ver.active_instance().map(|i| i.manifest.id.clone()));
                target_id.filter(|id| !ws.loading && ws.active_instance_id.as_deref() != Some(id))
            } else {
                None
            };
            (
                needs_search,
                modpack_info,
                dp_inst,
                mr.filter_sync_seq,
                mr.game_version.clone(),
                mr.loader.clone(),
            )
        };

        let type_changed = self.filter_synced_project_type != Some(project_type);
        let filter_preset_changed = self.last_filter_sync_seq != filter_sync_seq;

        if type_changed || filter_preset_changed {
            let loader_opts = loader_options_for(project_type);
            let loader_idx = synced_loader
                .as_deref()
                .and_then(|val| {
                    loader_opts
                        .iter()
                        .position(|opt| opt.value.eq_ignore_ascii_case(val))
                        .map(|i| i + 1)
                })
                .unwrap_or(0);
            if type_changed {
                let loader_items = build_filter_select_items(loader_opts);
                self.community_loader_select.update(cx, |sel, cx| {
                    sel.set_items(SearchableVec::new(loader_items), window, cx);
                    sel.set_selected_index(Some(IndexPath::new(loader_idx)), window, cx);
                });
            } else {
                self.community_loader_select.update(cx, |sel, cx| {
                    sel.set_selected_index(Some(IndexPath::new(loader_idx)), window, cx);
                });
            }
            if filter_preset_changed {
                let mc_text = synced_mc.unwrap_or_default();
                self.community_mc_input
                    .update(cx, |inp, cx| inp.set_value(mc_text, window, cx));
                self.last_filter_sync_seq = filter_sync_seq;
            }
            self.mc_version_popover_open = false;
            self.category_popover_open = false;
            self.filter_synced_project_type = Some(project_type);
        }

        if needs_search {
            modrinth_actions::switch_project_type_and_search(cx, project_type);
        }
        if let Some((pid, title)) = selected_modpack {
            if self.last_modpack_project_id.as_deref() != Some(pid.as_str()) {
                self.modpack_name_input
                    .update(cx, |inp, cx| inp.set_value(title, window, cx));
                self.last_modpack_project_id = Some(pid);
            }
        } else {
            self.last_modpack_project_id = None;
        }
        if let Some(inst_id) = datapack_world_inst {
            worlds_actions::refresh_instance_worlds(cx, inst_id);
        }
    }
}

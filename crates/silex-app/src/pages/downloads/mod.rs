//! 原版下载中心、Modrinth 社区资源检索详情与并发任务队列视图。
//!
//! 左侧固定 `192px` 极简窄栏严格对照 `docs/specs/ui-design.md` 与冻结原型实现。

mod community;
mod install_confirm;
mod loader_drawer;
mod loader_picker;
mod manifest_groups;
mod minecraft;
mod tasks;

use gpui_kit::assets::IconName;
use gpui_kit::component::IndexPath;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::select::{SearchableVec, SelectEvent, SelectState};
use gpui_kit::{
    AppContext, Context, Entity, IntoElement, ParentElement, Render, SharedString, Styled,
    Subscription, Window, div,
};
use rust_i18n::t;
use silex_content::modrinth::{ProjectType, SearchSort};

use crate::components::{SidebarNav, SidebarNavGroup, SidebarNavItem};
use crate::state::AppState;
use crate::state::downloads::community::{
    FilterOption, actions as modrinth_actions, category_to_project_type, loader_options_for,
};
use crate::state::downloads::{DownloadCategory, actions as download_actions};
use crate::state::instances::worlds as worlds_actions;

pub(crate) type FilterSelect = Entity<SelectState<SearchableVec<SharedString>>>;

/// 社区资源排序选项列表（与排序下拉框索引一一对应）。
pub(crate) const COMMUNITY_SORT_OPTIONS: &[(SearchSort, &str)] = &[
    (SearchSort::Relevance, "downloads.sort_relevance"),
    (SearchSort::Downloads, "downloads.sort_downloads"),
    (SearchSort::Follows, "downloads.sort_follows"),
    (SearchSort::Updated, "downloads.sort_updated"),
    (SearchSort::Newest, "downloads.sort_newest"),
];

fn build_filter_select_items(options: &[FilterOption]) -> Vec<SharedString> {
    let mut items = Vec::with_capacity(options.len() + 1);
    items.push(SharedString::from(t!("downloads.community_all").to_string()));
    for opt in options {
        items.push(SharedString::from(t!(opt.i18n_key).to_string()));
    }
    items
}

fn build_sort_select_items() -> Vec<SharedString> {
    COMMUNITY_SORT_OPTIONS
        .iter()
        .map(|(_, key)| SharedString::from(t!(*key).to_string()))
        .collect()
}

/// Minecraft 原版清单可折叠手风琴分类展开状态。
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct ManifestAccordions {
    /// 正式版分组是否展开。
    pub(crate) release: bool,
    /// 预览版分组是否展开。
    pub(crate) snapshot: bool,
    /// 远古版分组是否展开。
    pub(crate) old: bool,
    /// 愚人节版分组是否展开。
    pub(crate) april_fools: bool,
}

/// 持有原生搜索输入状态、筛选下拉框状态、安装实例名输入与手风琴展开态的下载中心主视图实体。
pub(crate) struct DownloadsPage {
    pub(crate) search_input: Entity<InputState>,
    pub(crate) instance_name_input: Entity<InputState>,
    pub(crate) community_search_input: Entity<InputState>,
    pub(crate) community_mc_input: Entity<InputState>,
    pub(crate) mc_version_popover_open: bool,
    pub(crate) category_popover_open: bool,
    pub(crate) community_loader_select: FilterSelect,
    pub(crate) community_sort_select: FilterSelect,
    pub(crate) modpack_name_input: Entity<InputState>,
    pub(crate) accordions: ManifestAccordions,
    filter_synced_project_type: Option<ProjectType>,
    last_filter_sync_seq: u64,
    last_selected_version: Option<String>,
    last_modpack_project_id: Option<String>,
    manifest_requested: bool,
    _subscriptions: Vec<Subscription>,
}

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
                    let current = cx.global::<AppState>().community.read(cx).game_version.clone();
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
            category_popover_open: false,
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

    /// 切换某个分类标签的选中状态（多选，不关闭弹层）并立即触发搜索。
    pub(crate) fn toggle_community_category(&mut self, category: String, cx: &mut Context<Self>) {
        let mr = cx.global::<AppState>().community.clone();
        mr.update(cx, |s, cx| s.toggle_category(category, cx));
        modrinth_actions::search_projects(cx, true);
        cx.notify();
    }

    /// 清空已选分类标签并触发搜索。
    pub(crate) fn clear_community_categories(&mut self, cx: &mut Context<Self>) {
        self.category_popover_open = false;
        let mr = cx.global::<AppState>().community.clone();
        mr.update(cx, |s, cx| s.clear_categories(cx));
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
        self.mc_version_popover_open = false;
        let mr = cx.global::<AppState>().community.clone();
        mr.update(cx, |s, cx| s.set_game_version(version, cx));
        modrinth_actions::search_projects(cx, true);
        cx.notify();
    }

    /// 一键清空所有社区资源筛选条件并同步重置全部下拉框与版本输入框。
    pub(crate) fn clear_community_filters(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.community_mc_input
            .update(cx, |inp, cx| inp.set_value(String::new(), window, cx));
        self.mc_version_popover_open = false;
        self.category_popover_open = false;
        self.community_loader_select.update(cx, |sel, cx| {
            sel.set_selected_index(Some(IndexPath::new(0)), window, cx);
        });
        self.community_sort_select.update(cx, |sel, cx| {
            sel.set_selected_index(Some(IndexPath::new(0)), window, cx);
        });
        let mr = cx.global::<AppState>().community.clone();
        mr.update(cx, |s, cx| s.clear_filters(cx));
        modrinth_actions::search_projects(cx, true);
        cx.notify();
    }

    fn build_sidebar(&self, cx: &mut Context<Self>) -> SidebarNav {
        let active = cx.global::<AppState>().downloads.read(cx).category;

        let make_item = |id: &'static str, label: String, icon: IconName, cat: DownloadCategory| {
            SidebarNavItem::new(id, label)
                .icon(icon)
                .active(active == cat)
                .on_click(move |_, _, cx| {
                    let dl = cx.global::<AppState>().downloads.clone();
                    dl.update(cx, |s, cx| s.set_category(cat, cx));
                    if let Some(pt) = category_to_project_type(cat) {
                        modrinth_actions::switch_project_type_and_search(cx, pt);
                    } else {
                        let mr = cx.global::<AppState>().community.clone();
                        mr.update(cx, |s, cx| s.close_detail(cx));
                    }
                })
        };

        SidebarNav::new(vec![
            SidebarNavGroup::unlabelled(vec![make_item(
                "dl-nav-mc",
                t!("downloads.cat_minecraft").to_string(),
                IconName::Box,
                DownloadCategory::Minecraft,
            )]),
            SidebarNavGroup::labelled(
                t!("downloads.cat_community").to_string(),
                vec![
                    make_item(
                        "dl-nav-mods",
                        t!("downloads.cat_mods").to_string(),
                        IconName::Puzzle,
                        DownloadCategory::Mods,
                    ),
                    make_item(
                        "dl-nav-modpacks",
                        t!("downloads.cat_modpacks").to_string(),
                        IconName::Package,
                        DownloadCategory::Modpacks,
                    ),
                    make_item(
                        "dl-nav-datapacks",
                        t!("downloads.cat_datapacks").to_string(),
                        IconName::Database,
                        DownloadCategory::Datapacks,
                    ),
                    make_item(
                        "dl-nav-resourcepacks",
                        t!("downloads.cat_resourcepacks").to_string(),
                        IconName::Image,
                        DownloadCategory::Resourcepacks,
                    ),
                    make_item(
                        "dl-nav-shaders",
                        t!("downloads.cat_shaders").to_string(),
                        IconName::Sparkles,
                        DownloadCategory::Shaders,
                    ),
                ],
            ),
        ])
    }

    fn sync_community_side_effects(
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

impl Render for DownloadsPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !self.manifest_requested {
            let needs_fetch = {
                let dl = cx.global::<AppState>().downloads.read(cx);
                dl.manifest.is_none() && !dl.manifest_loading
            };
            self.manifest_requested = true;
            if needs_fetch {
                download_actions::fetch_manifest(cx);
            }
        }

        let selected_version = cx
            .global::<AppState>()
            .downloads
            .read(cx)
            .selected_version_id
            .clone();
        if selected_version != self.last_selected_version {
            if let Some(ref ver) = selected_version {
                let ver_text = ver.clone();
                self.instance_name_input
                    .update(cx, |inp, cx| inp.set_value(ver_text, window, cx));
            }
            self.last_selected_version = selected_version;
        }

        let category = cx.global::<AppState>().downloads.read(cx).category;
        let content = match category {
            DownloadCategory::Minecraft => {
                minecraft::render_minecraft_view(self, window, cx).into_any_element()
            }
            DownloadCategory::Tasks => tasks::render_tasks_view(cx).into_any_element(),
            other => {
                let pt = category_to_project_type(other).unwrap_or(ProjectType::Mod);
                self.sync_community_side_effects(pt, window, cx);
                community::render_community_view(self, pt, window, cx).into_any_element()
            }
        };

        div()
            .flex_1()
            .min_h_0()
            .w_full()
            .flex()
            .flex_row()
            .overflow_hidden()
            .child(self.build_sidebar(cx))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .min_h_0()
                    .h_full()
                    .flex()
                    .flex_col()
                    .overflow_hidden()
                    .child(content),
            )
    }
}

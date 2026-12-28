//! 原版下载中心、Modrinth 社区资源检索详情与并发任务队列视图。
//!
//! 左侧固定 `192px` 极简窄栏严格对照 `docs/reference/specs/ui-design.md` 与冻结原型实现。

use gpui_kit::assets::IconName;
use gpui_kit::component::input::InputState;
use gpui_kit::{
    Context, Entity, IntoElement, ParentElement, Render, ScrollHandle, Styled, Subscription,
    Window, div,
};
use rust_i18n::t;
use silex_content::modrinth::{ProjectType, SearchSort};

use crate::features::community::{actions as modrinth_actions, category_to_project_type};
use crate::features::downloads::core::actions as download_actions;
use crate::features::downloads::{DownloadCategory, DownloadStoreGlobal, minecraft, tasks};
use crate::infra::i18n::AppLocale;
use crate::ui::widgets::{SidebarNav, SidebarNavGroup, SidebarNavItem};

/// 社区资源排序选项列表（与排序弹出列表一一对应）。
pub(crate) const COMMUNITY_SORT_OPTIONS: &[(SearchSort, &str)] = &[
    (SearchSort::Relevance, "downloads.sort_relevance"),
    (SearchSort::Downloads, "downloads.sort_downloads"),
    (SearchSort::Follows, "downloads.sort_follows"),
    (SearchSort::Updated, "downloads.sort_updated"),
    (SearchSort::Newest, "downloads.sort_newest"),
];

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
    pub(crate) mc_version_popover_epoch: u64,
    pub(crate) loader_popover_open: bool,
    pub(crate) loader_popover_epoch: u64,
    pub(crate) category_popover_open: bool,
    pub(crate) category_popover_epoch: u64,
    pub(crate) sort_popover_open: bool,
    pub(crate) sort_popover_epoch: u64,
    pub(crate) community_scroll_handle: ScrollHandle,
    pub(crate) modpack_name_input: Entity<InputState>,
    pub(crate) accordions: ManifestAccordions,
    pub(super) filter_synced_project_type: Option<ProjectType>,
    pub(super) last_community_scroll_key: Option<(ProjectType, u32, u32, u64)>,
    pub(super) last_filter_sync_seq: u64,
    pub(super) last_selected_version: Option<String>,
    pub(super) last_modpack_project_id: Option<String>,
    pub(super) last_locale: AppLocale,
    pub(super) manifest_requested: bool,
    pub(super) _subscriptions: Vec<Subscription>,
}

impl DownloadsPage {
    /// 切换某个分类标签的选中状态（多选，不关闭弹层）并立即触发搜索。
    pub(crate) fn toggle_community_category(&mut self, category: String, cx: &mut Context<Self>) {
        let mr = crate::features::community::CommunityStoreGlobal::entity(cx);
        mr.update(cx, |s, cx| s.toggle_category(category, cx));
        modrinth_actions::search_projects(cx, true);
        cx.notify();
    }

    /// 清空已选分类标签并触发搜索。
    pub(crate) fn clear_community_categories(&mut self, cx: &mut Context<Self>) {
        self.category_popover_open = false;
        let mr = crate::features::community::CommunityStoreGlobal::entity(cx);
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
        let mr = crate::features::community::CommunityStoreGlobal::entity(cx);
        mr.update(cx, |s, cx| s.set_game_version(version, cx));
        modrinth_actions::search_projects(cx, true);
        cx.notify();
    }

    /// 选中或清空加载器筛选，关闭弹出列表并立即触发搜索。
    pub(crate) fn apply_community_loader(
        &mut self,
        loader: Option<String>,
        cx: &mut Context<Self>,
    ) {
        self.loader_popover_open = false;
        let mr = crate::features::community::CommunityStoreGlobal::entity(cx);
        mr.update(cx, |s, cx| s.set_loader(loader, cx));
        modrinth_actions::search_projects(cx, true);
        cx.notify();
    }

    /// 选中排序方式，关闭弹出列表并立即触发搜索。
    pub(crate) fn apply_community_sort(&mut self, sort: SearchSort, cx: &mut Context<Self>) {
        self.sort_popover_open = false;
        let mr = crate::features::community::CommunityStoreGlobal::entity(cx);
        mr.update(cx, |s, cx| s.set_sort(sort, cx));
        modrinth_actions::search_projects(cx, true);
        cx.notify();
    }

    /// 一键清空所有社区资源筛选条件并同步重置全部弹出层与版本输入框。
    pub(crate) fn clear_community_filters(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.community_mc_input
            .update(cx, |inp, cx| inp.set_value(String::new(), window, cx));
        self.mc_version_popover_open = false;
        self.loader_popover_open = false;
        self.category_popover_open = false;
        self.sort_popover_open = false;
        let mr = crate::features::community::CommunityStoreGlobal::entity(cx);
        mr.update(cx, |s, cx| s.clear_filters(cx));
        modrinth_actions::search_projects(cx, true);
        cx.notify();
    }

    fn build_sidebar(&self, cx: &mut Context<Self>) -> SidebarNav {
        let (active, running_count) = {
            let dl_entity = DownloadStoreGlobal::entity(cx);
            let dl = dl_entity.read(cx);
            (dl.category, dl.running_count())
        };
        let show_tasks = running_count > 0 || active == DownloadCategory::Tasks;
        let tasks_label = if running_count > 0 {
            format!("{} ({running_count})", t!("downloads.cat_tasks"))
        } else {
            t!("downloads.cat_tasks").to_string()
        };

        let make_item = |id: &'static str, label: String, icon: IconName, cat: DownloadCategory| {
            SidebarNavItem::new(id, label)
                .icon(icon)
                .active(active == cat)
                .on_click(move |_, _, cx| {
                    let dl = DownloadStoreGlobal::entity(cx);
                    let prev_cat = dl.read(cx).category;
                    dl.update(cx, |s, cx| s.set_category(cat, cx));
                    if let Some(pt) = category_to_project_type(cat) {
                        modrinth_actions::switch_project_type_and_search(cx, pt);
                    } else {
                        let mr = crate::features::community::CommunityStoreGlobal::entity(cx);
                        mr.update(cx, |s, cx| {
                            s.close_detail(cx);
                            s.cancel_prefetches();
                            if category_to_project_type(prev_cat).is_some() {
                                s.clear_icon_cache(cx);
                            }
                        });
                    }
                })
        };

        let mut groups = vec![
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
        ];

        if show_tasks {
            groups.push(SidebarNavGroup::unlabelled(vec![make_item(
                "dl-nav-tasks",
                tasks_label,
                IconName::Download,
                DownloadCategory::Tasks,
            )]));
        }

        SidebarNav::new(groups)
    }
}

impl Render for DownloadsPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.sync_locale_placeholders(window, cx);
        if !self.manifest_requested {
            let needs_fetch = {
                let dl_entity = DownloadStoreGlobal::entity(cx);
                let dl = dl_entity.read(cx);
                dl.manifest.is_none() && !dl.manifest_loading
            };
            self.manifest_requested = true;
            if needs_fetch {
                download_actions::fetch_manifest(cx);
            }
        }

        let selected_version = DownloadStoreGlobal::entity(cx)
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

        let category = DownloadStoreGlobal::entity(cx).read(cx).category;
        let content = match category {
            DownloadCategory::Minecraft => {
                minecraft::render_minecraft_view(self, window, cx).into_any_element()
            }
            DownloadCategory::Tasks => tasks::render_tasks_view(cx).into_any_element(),
            other => {
                let pt = category_to_project_type(other).unwrap_or(ProjectType::Mod);
                self.sync_community_side_effects(pt, window, cx);
                crate::features::community::view::render_community_view(self, pt, window, cx)
                    .into_any_element()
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

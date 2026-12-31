//! 原版下载中心、Modrinth 社区资源子视图宿主与并发任务队列视图。
//!
//! 左侧固定 `192px` 极简窄栏严格对照 `docs/reference/specs/ui-design.md` 与冻结原型实现。

use gpui_kit::assets::IconName;
use gpui_kit::component::input::InputState;
use gpui_kit::{
    Context, Entity, IntoElement, ParentElement, Render, Styled, Subscription, Window, div,
};
use rust_i18n::t;

use crate::app::downloads::{DownloadCategory, DownloadStoreGlobal};
use crate::features::community::view::CommunityView;
use crate::features::community::{
    CommunityStoreGlobal, actions as modrinth_actions, category_to_project_type,
};
use crate::features::downloads::core::actions as download_actions;
use crate::features::downloads::{minecraft, tasks};
use crate::infra::i18n::AppLocale;
use crate::ui::widgets::{SidebarNav, SidebarNavGroup, SidebarNavItem};

/// Minecraft 原版清单可折叠手风琴分类展开状态（按位存储各分类展开标志）。
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct ManifestAccordions {
    open_mask: u8,
}

impl ManifestAccordions {
    const RELEASE_BIT: u8 = 1 << 0;
    const SNAPSHOT_BIT: u8 = 1 << 1;
    const OLD_BIT: u8 = 1 << 2;
    const APRIL_FOOLS_BIT: u8 = 1 << 3;

    pub(super) fn is_release_open(self) -> bool {
        (self.open_mask & Self::RELEASE_BIT) != 0
    }

    pub(super) fn is_snapshot_open(self) -> bool {
        (self.open_mask & Self::SNAPSHOT_BIT) != 0
    }

    pub(super) fn is_old_open(self) -> bool {
        (self.open_mask & Self::OLD_BIT) != 0
    }

    pub(super) fn is_april_fools_open(self) -> bool {
        (self.open_mask & Self::APRIL_FOOLS_BIT) != 0
    }

    pub(super) fn toggle_bit(&mut self, bit: u8) {
        self.open_mask ^= bit;
    }

    pub(super) const fn bit_for(index: u8) -> u8 {
        1 << index
    }
}

/// 下载中心输入框与选中版本联动态。
pub(super) struct DownloadsInputState {
    pub(super) search: Entity<InputState>,
    pub(super) instance_name: Entity<InputState>,
    pub(super) last_selected_version: Option<String>,
}

/// 原版清单视图展开与初始化拉取状态。
pub(super) struct DownloadsMinecraftViewState {
    pub(super) accordions: ManifestAccordions,
    pub(super) manifest_requested: bool,
}

/// 下载中心子视图宿主、语言热切换与全局观察订阅态。
pub(super) struct DownloadsHostState {
    pub(super) community_view: Entity<CommunityView>,
    pub(super) last_locale: AppLocale,
    pub(super) _subscriptions: Vec<Subscription>,
}

/// 持有原版搜索输入、安装实例名输入、手风琴展开态与独立社区子视图的下载中心主视图实体。
pub(crate) struct DownloadsPage {
    pub(super) inputs: DownloadsInputState,
    pub(super) minecraft: DownloadsMinecraftViewState,
    pub(super) host: DownloadsHostState,
}

impl DownloadsPage {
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
                        let mr = CommunityStoreGlobal::entity(cx);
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
        if !self.minecraft.manifest_requested {
            let needs_fetch = {
                let dl_entity = DownloadStoreGlobal::entity(cx);
                let dl = dl_entity.read(cx);
                dl.manifest.is_none() && !dl.manifest_loading
            };
            self.minecraft.manifest_requested = true;
            if needs_fetch {
                download_actions::fetch_manifest(cx);
            }
        }

        let selection_changed = {
            let dl_entity = DownloadStoreGlobal::entity(cx);
            dl_entity.read(cx).selected_version_id.as_deref()
                != self.inputs.last_selected_version.as_deref()
        };
        if selection_changed {
            let selected_version = DownloadStoreGlobal::entity(cx)
                .read(cx)
                .selected_version_id
                .clone();
            if let Some(ref ver) = selected_version {
                let ver_text = ver.clone();
                self.inputs
                    .instance_name
                    .update(cx, |inp, cx| inp.set_value(ver_text, window, cx));
            }
            self.inputs.last_selected_version = selected_version;
        }

        let category = DownloadStoreGlobal::entity(cx).read(cx).category;
        let content = match category {
            DownloadCategory::Minecraft => {
                minecraft::render_minecraft_view(self, window, cx).into_any_element()
            }
            DownloadCategory::Tasks => tasks::render_tasks_view(cx).into_any_element(),
            _ => self.host.community_view.clone().into_any_element(),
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

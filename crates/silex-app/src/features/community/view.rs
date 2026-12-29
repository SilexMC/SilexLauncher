//! Modrinth 5 类社区资源检索、筛选、分页与详情安装视图入口。

mod detail;
mod filters;
mod list;
mod state;
mod target_picker;
mod widgets;

use gpui_kit::assets::IconName;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::{
    Context, InteractiveElement, IntoElement, ParentElement, Render, StatefulInteractiveElement,
    Styled, Window, div, px,
};
use rust_i18n::t;
use silex_content::modrinth::{ProjectType, SearchSort};

use crate::app::downloads::DownloadStoreGlobal;
use crate::features::community::category_to_project_type;
use crate::ui::theme::{LayoutTokens, SilexTheme};

pub(crate) use self::state::CommunityView;

/// 社区资源排序选项列表（与排序弹出列表一一对应）。
pub(crate) const COMMUNITY_SORT_OPTIONS: &[(SearchSort, &str)] = &[
    (SearchSort::Relevance, "downloads.sort_relevance"),
    (SearchSort::Downloads, "downloads.sort_downloads"),
    (SearchSort::Follows, "downloads.sort_follows"),
    (SearchSort::Updated, "downloads.sort_updated"),
    (SearchSort::Newest, "downloads.sort_newest"),
];

impl Render for CommunityView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.sync_locale_placeholders(window, cx);
        let category = DownloadStoreGlobal::entity(cx).read(cx).category;
        let project_type = category_to_project_type(category).unwrap_or(ProjectType::Mod);
        self.sync_community_side_effects(project_type, window, cx);

        let show_detail = {
            let mr = crate::features::community::CommunityStoreGlobal::entity(cx).read(cx);
            mr.detail.selected_project.is_some() || mr.detail.loading
        };
        if show_detail {
            return detail::render_detail_view(self, project_type, window, cx).into_any_element();
        }

        let tokens = SilexTheme::tokens(cx);
        let scroll_handle = &self.community_scroll_handle;
        let content = div()
            .id("dl-community-scroll-content")
            .flex_none()
            .h_auto()
            .min_h_full()
            .w_full()
            .p(px(LayoutTokens::PAGE_PADDING))
            .flex()
            .flex_col()
            .gap(px(14.0))
            .child(filters::render_filters(
                self,
                project_type,
                tokens,
                window,
                cx,
            ))
            .child(list::render_result_list(
                project_type,
                scroll_handle,
                tokens,
                window,
                cx,
            ));

        let scroll_area = div()
            .id("dl-community-scroll-area")
            .size_full()
            .flex()
            .flex_col()
            .overflow_y_scroll()
            .track_scroll(scroll_handle)
            .child(content);

        div()
            .id("dl-community-scrollbar")
            .relative()
            .flex_1()
            .min_h_0()
            .w_full()
            .flex()
            .flex_col()
            .child(scroll_area)
            .vertical_scrollbar(scroll_handle)
            .into_any_element()
    }
}

/// 返回社区项目类型对应的图标。
pub(super) const fn project_type_icon(project_type: ProjectType) -> IconName {
    match project_type {
        ProjectType::Mod => IconName::Puzzle,
        ProjectType::Modpack => IconName::Package,
        ProjectType::DataPack => IconName::Database,
        ProjectType::ResourcePack => IconName::Image,
        ProjectType::Shader => IconName::Sparkles,
        ProjectType::Unknown => IconName::Globe,
    }
}

/// 返回社区项目类型对应的本地化标题。
pub(super) fn project_type_title(project_type: ProjectType) -> String {
    match project_type {
        ProjectType::Mod => t!("downloads.cat_mods").to_string(),
        ProjectType::Modpack => t!("downloads.cat_modpacks").to_string(),
        ProjectType::DataPack => t!("downloads.cat_datapacks").to_string(),
        ProjectType::ResourcePack => t!("downloads.cat_resourcepacks").to_string(),
        ProjectType::Shader => t!("downloads.cat_shaders").to_string(),
        ProjectType::Unknown => t!("downloads.cat_community").to_string(),
    }
}

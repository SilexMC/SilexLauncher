//! Modrinth 5 类社区资源检索、筛选、分页与详情安装视图入口。

mod detail;
mod filters;
mod list;
mod target_picker;
mod target_picker_worlds;
mod widgets;

use gpui_kit::assets::IconName;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::{
    Context, InteractiveElement, IntoElement, ParentElement, StatefulInteractiveElement, Styled,
    Window, div, px,
};
use rust_i18n::t;
use silex_content::modrinth::ProjectType;

use crate::features::downloads::DownloadsPage;
use crate::state::AppState;
use crate::ui::theme::{LayoutTokens, SilexTheme};

/// 渲染指定 Modrinth 社区类别的搜索列表页或项目详情页。
pub(crate) fn render_community_view(
    page: &DownloadsPage,
    project_type: ProjectType,
    window: &mut Window,
    cx: &mut Context<DownloadsPage>,
) -> impl IntoElement {
    let show_detail = {
        let mr = cx.global::<AppState>().community.read(cx);
        mr.selected_project.is_some() || mr.detail_loading
    };
    if show_detail {
        return detail::render_detail_view(page, project_type, window, cx).into_any_element();
    }

    let tokens = SilexTheme::tokens(cx);
    let scroll_handle = &page.community_scroll_handle;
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
            page,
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

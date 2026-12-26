//! Modrinth 社区资源紧凑双层筛选卡：顶部搜索栏 + 单行四列下拉筛选条。

mod popover_list;
mod popovers;

use gpui_kit::assets::IconName;
use gpui_kit::component::Icon;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::Input;
use gpui_kit::component::select::Select;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{Context, FontWeight, IntoElement, ParentElement, Styled, div, px};
use rust_i18n::t;
use silex_content::modrinth::{ProjectType, SearchSort};

use crate::pages::downloads::DownloadsPage;
use crate::pages::downloads::community::filters::popovers::{
    render_category_multiselect_column, render_mc_combobox_column,
};
use crate::state::AppState;
use crate::state::downloads::community::{
    FilterOption, actions as modrinth_actions, available_mc_versions, category_options_for,
    loader_options_for,
};
use crate::theme::{LayoutTokens, ThemeTokens};

pub(super) const FILTER_CONTROL_HEIGHT: f32 = 32.0;

/// 渲染紧凑双层筛选卡（顶部搜索行 + 单行四列下拉筛选行）。
pub(super) fn render_filters(
    page: &DownloadsPage,
    project_type: ProjectType,
    tokens: ThemeTokens,
    cx: &mut Context<DownloadsPage>,
) -> impl IntoElement {
    let (sort, active_mc, active_loader, active_categories, has_filters, mc_versions) = {
        let app = cx.global::<AppState>();
        let mr = app.community.read(cx);
        let manifest = app.downloads.read(cx).manifest.clone();
        (
            mr.sort,
            mr.game_version.clone(),
            mr.loader.clone(),
            mr.categories.clone(),
            mr.has_active_filters(),
            available_mc_versions(manifest.as_ref()),
        )
    };

    let search_bar = div()
        .w_full()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(8.0))
        .child(
            div().flex_1().min_w_0().child(
                Input::new(&page.community_search_input).prefix(
                    Icon::new(IconName::Search)
                        .size(px(14.0))
                        .text_color(tokens.text_muted),
                ),
            ),
        )
        .child(
            Button::new("mr-search-btn")
                .primary()
                .icon(IconName::Search)
                .label(t!("downloads.community_search_btn").to_string())
                .on_click(|_, _, cx| modrinth_actions::search_projects(cx, true)),
        )
        .when(has_filters, |row| {
            row.child(
                Button::new("mr-clear-filters-btn")
                    .ghost()
                    .icon(IconName::X)
                    .label(t!("downloads.community_clear_filters").to_string())
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.clear_community_filters(window, cx);
                    })),
            )
        })
        .child(
            Button::new("mr-refresh-btn")
                .icon(IconName::RefreshCw)
                .tooltip(t!("common.refresh").to_string())
                .on_click(|_, _, cx| modrinth_actions::search_projects(cx, false)),
        );

    let loader_opts = loader_options_for(project_type);
    let cat_opts = category_options_for(project_type);

    let filter_row = div()
        .w_full()
        .flex()
        .flex_row()
        .items_end()
        .gap(px(10.0))
        .child(render_mc_combobox_column(
            page,
            mc_versions,
            active_mc.as_deref(),
            tokens,
            cx,
        ))
        .when(!loader_opts.is_empty(), |row| {
            row.child(render_select_column(
                t!("downloads.community_filter_loader").to_string(),
                active_loader.is_some(),
                tokens,
                Select::new(&page.community_loader_select)
                    .w_full()
                    .when(active_loader.is_some(), |s| {
                        s.border_color(tokens.accent.opacity(0.6))
                    }),
            ))
        })
        .when(!cat_opts.is_empty(), |row| {
            row.child(render_category_multiselect_column(
                page,
                cat_opts,
                active_categories,
                tokens,
                cx,
            ))
        })
        .child(render_select_column(
            t!("downloads.community_filter_sort").to_string(),
            sort != SearchSort::Relevance,
            tokens,
            Select::new(&page.community_sort_select)
                .w_full()
                .when(sort != SearchSort::Relevance, |s| {
                    s.border_color(tokens.accent.opacity(0.6))
                }),
        ));

    div()
        .w_full()
        .px(px(14.0))
        .py(px(12.0))
        .rounded(LayoutTokens::radius_card())
        .bg(tokens.surface_card)
        .border_1()
        .border_color(tokens.border_card)
        .shadow(tokens.shadow_card())
        .flex()
        .flex_col()
        .gap(px(10.0))
        .child(search_bar)
        .child(div().h(px(1.0)).w_full().bg(tokens.border_subtle))
        .child(filter_row)
}

pub(super) fn format_category_summary(options: &[FilterOption], selected: &[String]) -> String {
    if selected.is_empty() {
        return t!("downloads.community_all").to_string();
    }
    let labels: Vec<String> = options
        .iter()
        .filter(|opt| selected.iter().any(|s| s == opt.value))
        .map(|opt| t!(opt.i18n_key).to_string())
        .collect();
    match labels.len() {
        0 => t!("downloads.community_all").to_string(),
        1 => labels[0].clone(),
        2 => format!("{}、{}", labels[0], labels[1]),
        n => format!("{}、{} +{}", labels[0], labels[1], n - 2),
    }
}

pub(super) fn render_column_header(
    label: String,
    is_active: bool,
    tokens: ThemeTokens,
) -> impl IntoElement {
    div()
        .px(px(2.0))
        .flex()
        .flex_row()
        .items_center()
        .gap(px(5.0))
        .child(
            div()
                .text_size(px(11.5))
                .font_weight(FontWeight::MEDIUM)
                .text_color(if is_active {
                    tokens.accent
                } else {
                    tokens.text_muted
                })
                .child(label),
        )
        .when(is_active, |row| {
            row.child(div().size(px(5.0)).rounded_full().bg(tokens.accent))
        })
}

pub(super) fn render_control_shell(is_active: bool, tokens: ThemeTokens) -> gpui_kit::Div {
    div()
        .h(px(FILTER_CONTROL_HEIGHT))
        .w_full()
        .rounded(LayoutTokens::radius_sm())
        .bg(tokens.surface_input)
        .border_1()
        .border_color(if is_active {
            tokens.accent.opacity(0.6)
        } else {
            tokens.border_card
        })
        .flex()
        .flex_row()
        .items_center()
}

pub(super) fn render_select_column(
    label: String,
    is_active: bool,
    tokens: ThemeTokens,
    select: impl IntoElement,
) -> impl IntoElement {
    div()
        .flex_1()
        .min_w_0()
        .flex()
        .flex_col()
        .gap(px(4.0))
        .child(render_column_header(label, is_active, tokens))
        .child(select)
}

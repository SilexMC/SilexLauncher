//! Modrinth 社区资源关键词搜索栏与两行筛选条（排序 / 版本 / 加载器 / 分类）。

use gpui_kit::assets::IconName;
use gpui_kit::component::Icon;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::Input;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, Context, FontWeight, InteractiveElement, IntoElement, ParentElement,
    StatefulInteractiveElement, Styled, Window, div, px,
};
use rust_i18n::t;
use silex_content::modrinth::{ProjectType, SearchSort};

use crate::pages::downloads::DownloadsPage;
use crate::state::AppState;
use crate::state::downloads::community::{
    actions as modrinth_actions, available_mc_versions, category_options_for, loader_options_for,
};
use crate::theme::{LayoutTokens, ThemeTokens};

const SORT_OPTIONS: &[(SearchSort, &str)] = &[
    (SearchSort::Relevance, "downloads.sort_relevance"),
    (SearchSort::Downloads, "downloads.sort_downloads"),
    (SearchSort::Follows, "downloads.sort_follows"),
    (SearchSort::Updated, "downloads.sort_updated"),
    (SearchSort::Newest, "downloads.sort_newest"),
];

/// 渲染顶部搜索栏与两行筛选项卡片。
pub(super) fn render_filters(
    page: &DownloadsPage,
    project_type: ProjectType,
    tokens: ThemeTokens,
    cx: &mut Context<DownloadsPage>,
) -> impl IntoElement {
    let (sort, active_mc, active_loader, active_category, searching, has_filters, mc_versions) = {
        let app = cx.global::<AppState>();
        let mr = app.community.read(cx);
        let manifest = app.downloads.read(cx).manifest.clone();
        (
            mr.sort,
            mr.game_version.clone(),
            mr.loader.clone(),
            mr.category.clone(),
            mr.searching,
            mr.has_active_filters(),
            available_mc_versions(manifest.as_ref()),
        )
    };

    let search_bar = div()
        .w_full()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(10.0))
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
                    .icon(IconName::X)
                    .label(t!("downloads.community_clear_filters").to_string())
                    .on_click(|_, _, cx| {
                        let mr = cx.global::<AppState>().community.clone();
                        mr.update(cx, |s, cx| s.clear_filters(cx));
                        modrinth_actions::search_projects(cx, true);
                    }),
            )
        })
        .child(
            Button::new("mr-refresh-btn")
                .icon(IconName::RefreshCw)
                .label(if searching {
                    t!("common.loading").to_string()
                } else {
                    t!("common.refresh").to_string()
                })
                .on_click(|_, _, cx| modrinth_actions::search_projects(cx, false)),
        );

    let loader_opts = loader_options_for(project_type);
    let cat_opts = category_options_for(project_type);

    let row_one = div()
        .w_full()
        .flex()
        .flex_row()
        .flex_wrap()
        .items_center()
        .gap(px(16.0))
        .child(render_sort_group(sort, tokens))
        .child(render_mc_group(mc_versions, active_mc.as_deref(), tokens));

    let row_two = div()
        .w_full()
        .flex()
        .flex_row()
        .flex_wrap()
        .items_center()
        .gap(px(16.0))
        .when(!loader_opts.is_empty(), |row| {
            row.child(render_loader_group(
                loader_opts,
                active_loader.as_deref(),
                tokens,
            ))
        })
        .when(!cat_opts.is_empty(), |row| {
            row.child(render_category_group(
                cat_opts,
                active_category.as_deref(),
                tokens,
            ))
        });

    div()
        .w_full()
        .p(px(14.0))
        .rounded(LayoutTokens::radius_card())
        .bg(tokens.surface_card)
        .border_1()
        .border_color(tokens.border_card)
        .shadow(tokens.shadow_card())
        .flex()
        .flex_col()
        .gap(px(12.0))
        .child(search_bar)
        .child(div().h(px(1.0)).w_full().bg(tokens.border_subtle))
        .child(row_one)
        .child(row_two)
}

fn render_group_label(label: String, tokens: ThemeTokens) -> impl IntoElement {
    div()
        .text_size(px(12.0))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(tokens.text_muted)
        .flex_shrink_0()
        .child(label)
}

fn render_sort_group(active: SearchSort, tokens: ThemeTokens) -> impl IntoElement {
    div()
        .flex()
        .flex_row()
        .flex_wrap()
        .items_center()
        .gap(px(6.0))
        .child(render_group_label(
            t!("downloads.community_filter_sort").to_string(),
            tokens,
        ))
        .children(SORT_OPTIONS.iter().enumerate().map(|(idx, (sort, key))| {
            let val = *sort;
            render_filter_chip(
                ("mr-sort-chip", idx),
                t!(*key).to_string(),
                active == val,
                tokens,
                move |_, _, cx| {
                    let mr = cx.global::<AppState>().community.clone();
                    mr.update(cx, |s, cx| s.set_sort(val, cx));
                    modrinth_actions::search_projects(cx, true);
                },
            )
        }))
}

fn render_mc_group(
    versions: Vec<String>,
    active: Option<&str>,
    tokens: ThemeTokens,
) -> impl IntoElement {
    let active_owned = active.map(str::to_owned);
    div()
        .flex()
        .flex_row()
        .flex_wrap()
        .items_center()
        .gap(px(6.0))
        .child(render_group_label(
            t!("downloads.community_filter_mc").to_string(),
            tokens,
        ))
        .child(render_filter_chip(
            ("mr-mc-chip", usize::MAX),
            t!("downloads.community_all").to_string(),
            active_owned.is_none(),
            tokens,
            |_, _, cx| {
                let mr = cx.global::<AppState>().community.clone();
                mr.update(cx, |s, cx| s.set_game_version(None, cx));
                modrinth_actions::search_projects(cx, true);
            },
        ))
        .children(versions.into_iter().enumerate().map(|(idx, ver)| {
            let is_active = active_owned.as_deref() == Some(ver.as_str());
            let ver_for_click = ver.clone();
            render_filter_chip(
                ("mr-mc-chip", idx),
                ver,
                is_active,
                tokens,
                move |_, _, cx| {
                    let mr = cx.global::<AppState>().community.clone();
                    mr.update(cx, |s, cx| {
                        s.set_game_version(Some(ver_for_click.clone()), cx)
                    });
                    modrinth_actions::search_projects(cx, true);
                },
            )
        }))
}

fn render_loader_group(
    options: &'static [crate::state::downloads::community::FilterOption],
    active: Option<&str>,
    tokens: ThemeTokens,
) -> impl IntoElement {
    let active_owned = active.map(str::to_owned);
    div()
        .flex()
        .flex_row()
        .flex_wrap()
        .items_center()
        .gap(px(6.0))
        .child(render_group_label(
            t!("downloads.community_filter_loader").to_string(),
            tokens,
        ))
        .child(render_filter_chip(
            ("mr-loader-chip", usize::MAX),
            t!("downloads.community_all").to_string(),
            active_owned.is_none(),
            tokens,
            |_, _, cx| {
                let mr = cx.global::<AppState>().community.clone();
                mr.update(cx, |s, cx| s.set_loader(None, cx));
                modrinth_actions::search_projects(cx, true);
            },
        ))
        .children(options.iter().enumerate().map(|(idx, opt)| {
            let is_active = active_owned.as_deref() == Some(opt.value);
            let val = opt.value;
            render_filter_chip(
                ("mr-loader-chip", idx),
                t!(opt.i18n_key).to_string(),
                is_active,
                tokens,
                move |_, _, cx| {
                    let mr = cx.global::<AppState>().community.clone();
                    mr.update(cx, |s, cx| s.set_loader(Some(val.to_owned()), cx));
                    modrinth_actions::search_projects(cx, true);
                },
            )
        }))
}

fn render_category_group(
    options: &'static [crate::state::downloads::community::FilterOption],
    active: Option<&str>,
    tokens: ThemeTokens,
) -> impl IntoElement {
    let active_owned = active.map(str::to_owned);
    div()
        .flex()
        .flex_row()
        .flex_wrap()
        .items_center()
        .gap(px(6.0))
        .child(render_group_label(
            t!("downloads.community_filter_category").to_string(),
            tokens,
        ))
        .child(render_filter_chip(
            ("mr-cat-chip", usize::MAX),
            t!("downloads.community_all").to_string(),
            active_owned.is_none(),
            tokens,
            |_, _, cx| {
                let mr = cx.global::<AppState>().community.clone();
                mr.update(cx, |s, cx| s.set_category(None, cx));
                modrinth_actions::search_projects(cx, true);
            },
        ))
        .children(options.iter().enumerate().map(|(idx, opt)| {
            let is_active = active_owned.as_deref() == Some(opt.value);
            let val = opt.value;
            render_filter_chip(
                ("mr-cat-chip", idx),
                t!(opt.i18n_key).to_string(),
                is_active,
                tokens,
                move |_, _, cx| {
                    let mr = cx.global::<AppState>().community.clone();
                    mr.update(cx, |s, cx| s.set_category(Some(val.to_owned()), cx));
                    modrinth_actions::search_projects(cx, true);
                },
            )
        }))
}

fn render_filter_chip(
    id: (&'static str, usize),
    label: String,
    active: bool,
    tokens: ThemeTokens,
    on_click: impl Fn(&gpui_kit::ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    div()
        .id(id)
        .px(px(10.0))
        .py(px(4.0))
        .rounded(LayoutTokens::radius_pill())
        .bg(if active {
            tokens.accent_soft
        } else {
            tokens.surface_item
        })
        .border_1()
        .border_color(if active {
            tokens.accent.opacity(0.55)
        } else {
            tokens.border_subtle
        })
        .text_size(px(12.0))
        .font_weight(if active {
            FontWeight::SEMIBOLD
        } else {
            FontWeight::NORMAL
        })
        .text_color(if active {
            tokens.accent
        } else {
            tokens.text_secondary
        })
        .cursor_pointer()
        .hover(move |s| {
            s.bg(if active {
                tokens.accent_soft
            } else {
                tokens.surface_item_hover
            })
            .border_color(tokens.accent.opacity(0.45))
        })
        .on_click(on_click)
        .child(label)
}

//! Modrinth 社区资源紧凑双层筛选卡：顶部搜索栏 + 单行四列下拉筛选条（可手输游戏版本 / 加载器 / 多选分类 / 排序）。

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::Input;
use gpui_kit::component::popover::Popover;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::select::Select;
use gpui_kit::component::{Icon, Sizable as _};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Anchor, Context, Entity, FontWeight, InteractiveElement, IntoElement, ParentElement,
    StatefulInteractiveElement, StyleRefinement, Styled, div, px,
};
use rust_i18n::t;
use silex_content::modrinth::{ProjectType, SearchSort};

use crate::pages::downloads::DownloadsPage;
use crate::state::AppState;
use crate::state::downloads::community::{
    FilterOption, actions as modrinth_actions, available_mc_versions, category_options_for,
    loader_options_for,
};
use crate::theme::{LayoutTokens, ThemeTokens};

const FILTER_CONTROL_HEIGHT: f32 = 32.0;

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

fn render_column_header(label: String, is_active: bool, tokens: ThemeTokens) -> impl IntoElement {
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

fn render_control_shell(is_active: bool, tokens: ThemeTokens) -> gpui_kit::Div {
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

fn render_select_column(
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

fn render_mc_combobox_column(
    page: &DownloadsPage,
    versions: Vec<String>,
    active_mc: Option<&str>,
    tokens: ThemeTokens,
    cx: &mut Context<DownloadsPage>,
) -> impl IntoElement {
    let is_active = active_mc.is_some();
    let active_owned = active_mc.map(str::to_owned);
    let page_entity_toggle = cx.entity().clone();
    let page_entity_pick = cx.entity().clone();

    let popover = Popover::new("mr-mc-version-popover")
        .anchor(Anchor::TopRight)
        .open(page.mc_version_popover_open)
        .on_open_change(move |open, _window, cx| {
            page_entity_toggle.update(cx, |this, cx| {
                this.mc_version_popover_open = *open;
                cx.notify();
            });
        })
        .trigger(
            Button::new("mr-mc-dropdown-trigger")
                .ghost()
                .xsmall()
                .h(px(26.0))
                .w(px(26.0))
                .child(
                    Icon::new(IconName::ChevronDown)
                        .size(px(14.0))
                        .text_color(tokens.text_muted),
                ),
        )
        .content(move |_state, _window, _cx| {
            render_mc_version_popover_list(
                &versions,
                active_owned.as_deref(),
                page_entity_pick.clone(),
                tokens,
            )
        });

    let shell = render_control_shell(is_active, tokens)
        .pl(px(4.0))
        .pr(px(4.0))
        .gap(px(2.0))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .h_full()
                .flex()
                .items_center()
                .child(Input::new(&page.community_mc_input).appearance(false)),
        )
        .when(is_active, |row| {
            row.child(
                Button::new("mr-mc-clear-btn")
                    .ghost()
                    .xsmall()
                    .h(px(24.0))
                    .w(px(24.0))
                    .child(
                        Icon::new(IconName::X)
                            .size(px(12.0))
                            .text_color(tokens.text_muted),
                    )
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.apply_community_mc_version(None, window, cx);
                    })),
            )
        })
        .child(popover);

    div()
        .flex_1()
        .min_w_0()
        .flex()
        .flex_col()
        .gap(px(4.0))
        .child(render_column_header(
            t!("downloads.community_filter_mc").to_string(),
            is_active,
            tokens,
        ))
        .child(shell)
}

fn format_category_summary(options: &[FilterOption], selected: &[String]) -> String {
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

fn render_category_multiselect_column(
    page: &DownloadsPage,
    options: &'static [FilterOption],
    active_categories: Vec<String>,
    tokens: ThemeTokens,
    cx: &mut Context<DownloadsPage>,
) -> impl IntoElement {
    let is_active = !active_categories.is_empty();
    let summary = format_category_summary(options, &active_categories);
    let page_entity_toggle = cx.entity().clone();
    let page_entity_pick = cx.entity().clone();

    let mut trigger_style = StyleRefinement::default();
    trigger_style.size.width = Some(gpui_kit::relative(1.0).into());
    trigger_style.size.height = Some(gpui_kit::relative(1.0).into());

    let popover = Popover::new("mr-category-multiselect-popover")
        .anchor(Anchor::TopLeft)
        .trigger_style(trigger_style)
        .open(page.category_popover_open)
        .on_open_change(move |open, _window, cx| {
            page_entity_toggle.update(cx, |this, cx| {
                this.category_popover_open = *open;
                cx.notify();
            });
        })
        .trigger(
            Button::new("mr-category-multiselect-trigger")
                .ghost()
                .w_full()
                .h(px(FILTER_CONTROL_HEIGHT - 2.0))
                .py_0()
                .px(px(10.0))
                .child(
                    div()
                        .w_full()
                        .h_full()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap(px(6.0))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_left()
                                .text_size(px(14.0))
                                .font_weight(FontWeight::NORMAL)
                                .text_color(tokens.text_primary)
                                .child(summary),
                        )
                        .child(
                            Icon::new(IconName::ChevronDown)
                                .size(px(14.0))
                                .text_color(tokens.text_muted),
                        ),
                ),
        )
        .content(move |_state, _window, _cx| {
            render_category_popover_list(
                options,
                &active_categories,
                page_entity_pick.clone(),
                tokens,
            )
        });

    div()
        .flex_1()
        .min_w_0()
        .flex()
        .flex_col()
        .gap(px(4.0))
        .child(render_column_header(
            t!("downloads.community_filter_category").to_string(),
            is_active,
            tokens,
        ))
        .child(render_control_shell(is_active, tokens).child(popover))
}

fn render_category_popover_list(
    options: &'static [FilterOption],
    selected: &[String],
    page_entity: Entity<DownloadsPage>,
    tokens: ThemeTokens,
) -> gpui_kit::Div {
    let all_selected = selected.is_empty();
    let entity_all = page_entity.clone();

    div()
        .w(px(200.0))
        .flex()
        .flex_col()
        .gap(px(2.0))
        .child(render_mc_option_row(
            ("mr-cat-opt-all", 0usize),
            t!("downloads.community_all").to_string(),
            all_selected,
            tokens,
            move |_, _window, cx| {
                entity_all.update(cx, |this, cx| {
                    this.clear_community_categories(cx);
                });
            },
        ))
        .child(div().h(px(1.0)).w_full().my(px(2.0)).bg(tokens.border_subtle))
        .child(
            div()
                .id("mr-cat-multi-scroll")
                .max_h(px(240.0))
                .w_full()
                .flex()
                .flex_col()
                .gap(px(1.0))
                .children(options.iter().enumerate().map(|(idx, opt)| {
                    let is_checked = selected.iter().any(|s| s == opt.value);
                    let val_owned = opt.value.to_owned();
                    let entity = page_entity.clone();
                    render_category_check_row(
                        ("mr-cat-opt", idx),
                        t!(opt.i18n_key).to_string(),
                        is_checked,
                        tokens,
                        move |_, _window, cx| {
                            let val = val_owned.clone();
                            entity.update(cx, |this, cx| {
                                this.toggle_community_category(val, cx);
                            });
                        },
                    )
                }))
                .overflow_y_scrollbar(),
        )
}

fn render_category_check_row<F>(
    id: (&'static str, usize),
    label: String,
    checked: bool,
    tokens: ThemeTokens,
    on_click: F,
) -> impl IntoElement
where
    F: Fn(&gpui_kit::ClickEvent, &mut gpui_kit::Window, &mut gpui_kit::App) + 'static,
{
    div()
        .id(id)
        .w_full()
        .px(px(10.0))
        .py(px(6.0))
        .rounded(px(6.0))
        .cursor_pointer()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(8.0))
        .text_size(px(12.5))
        .font_weight(if checked {
            FontWeight::SEMIBOLD
        } else {
            FontWeight::NORMAL
        })
        .text_color(if checked {
            tokens.accent
        } else {
            tokens.text_primary
        })
        .when(checked, |row| row.bg(tokens.accent.opacity(0.14)))
        .hover(move |s| s.bg(tokens.surface_item_hover))
        .on_click(on_click)
        .child(
            div()
                .size(px(14.0))
                .rounded(px(4.0))
                .border_1()
                .border_color(if checked {
                    tokens.accent
                } else {
                    tokens.border_strong
                })
                .when(checked, |box_el| box_el.bg(tokens.accent))
                .flex()
                .items_center()
                .justify_center()
                .when(checked, |box_el| {
                    box_el.child(
                        Icon::new(IconName::Check)
                            .size(px(10.0))
                            .text_color(tokens.bg_window),
                    )
                }),
        )
        .child(div().flex_1().min_w_0().truncate().child(label))
}

fn render_mc_version_popover_list(
    versions: &[String],
    active: Option<&str>,
    page_entity: Entity<DownloadsPage>,
    tokens: ThemeTokens,
) -> gpui_kit::Div {
    let all_selected = active.is_none();
    let entity_all = page_entity.clone();

    div()
        .w(px(192.0))
        .flex()
        .flex_col()
        .gap(px(2.0))
        .child(render_mc_option_row(
            ("mr-mc-opt-all", 0usize),
            t!("downloads.community_all").to_string(),
            all_selected,
            tokens,
            move |_, window, cx| {
                entity_all.update(cx, |this, cx| {
                    this.apply_community_mc_version(None, window, cx);
                });
            },
        ))
        .child(div().h(px(1.0)).w_full().my(px(2.0)).bg(tokens.border_subtle))
        .child(
            div()
                .id("mr-mc-version-scroll")
                .max_h(px(240.0))
                .w_full()
                .flex()
                .flex_col()
                .gap(px(1.0))
                .children(versions.iter().enumerate().map(|(idx, ver)| {
                    let is_selected = active == Some(ver.as_str());
                    let ver_owned = ver.clone();
                    let entity = page_entity.clone();
                    render_mc_option_row(
                        ("mr-mc-opt", idx),
                        ver.clone(),
                        is_selected,
                        tokens,
                        move |_, window, cx| {
                            let picked = ver_owned.clone();
                            entity.update(cx, |this, cx| {
                                this.apply_community_mc_version(Some(picked), window, cx);
                            });
                        },
                    )
                }))
                .overflow_y_scrollbar(),
        )
}

fn render_mc_option_row<F>(
    id: (&'static str, usize),
    label: String,
    selected: bool,
    tokens: ThemeTokens,
    on_click: F,
) -> impl IntoElement
where
    F: Fn(&gpui_kit::ClickEvent, &mut gpui_kit::Window, &mut gpui_kit::App) + 'static,
{
    div()
        .id(id)
        .w_full()
        .px(px(10.0))
        .py(px(6.0))
        .rounded(px(6.0))
        .cursor_pointer()
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .gap(px(8.0))
        .text_size(px(12.5))
        .font_weight(if selected {
            FontWeight::SEMIBOLD
        } else {
            FontWeight::NORMAL
        })
        .text_color(if selected {
            tokens.accent
        } else {
            tokens.text_primary
        })
        .when(selected, |row| row.bg(tokens.accent.opacity(0.14)))
        .hover(move |s| s.bg(tokens.surface_item_hover))
        .on_click(on_click)
        .child(div().truncate().child(label))
        .when(selected, |row| {
            row.child(
                Icon::new(IconName::Check)
                    .size(px(13.0))
                    .text_color(tokens.accent),
            )
        })
}

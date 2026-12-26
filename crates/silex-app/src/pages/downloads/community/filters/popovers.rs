//! Modrinth 筛选栏弹出菜单控件：可手输 MC 版本组合框、加载器/排序弹性单选与分类多选弹出列表。

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::Input;
use gpui_kit::component::popover::Popover;
use gpui_kit::component::{Icon, Sizable as _};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Anchor, App, Context, Entity, FontWeight, IntoElement, ParentElement, StyleRefinement, Styled,
    Window, div, px,
};
use rust_i18n::t;
use silex_content::modrinth::SearchSort;

use crate::pages::downloads::community::filters::popover_list::{
    render_category_popover_shell, render_checkbox_option_row, render_spring_single_select_shell,
};
use crate::pages::downloads::community::filters::{
    FILTER_CONTROL_HEIGHT, format_category_summary, render_column_header, render_control_shell,
};
use crate::pages::downloads::{COMMUNITY_SORT_OPTIONS, DownloadsPage};
use crate::state::downloads::community::FilterOption;
use crate::theme::ThemeTokens;

/// 渲染支持手输与下拉选择的 Minecraft 版本组合框列。
pub(super) fn render_mc_combobox_column(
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

    let mc_open = page.mc_version_popover_open;
    let mc_epoch = page.mc_version_popover_epoch;
    let mc_chevron = if mc_open {
        IconName::ChevronUp
    } else {
        IconName::ChevronDown
    };

    let popover = Popover::new("mr-mc-version-popover")
        .anchor(Anchor::TopRight)
        .open(mc_open)
        .on_open_change(move |open, _window, cx| {
            page_entity_toggle.update(cx, |this, cx| {
                if *open && !this.mc_version_popover_open {
                    this.mc_version_popover_epoch = this.mc_version_popover_epoch.wrapping_add(1);
                }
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
                    Icon::new(mc_chevron)
                        .size(px(14.0))
                        .text_color(if mc_open {
                            tokens.accent
                        } else {
                            tokens.text_muted
                        }),
                ),
        )
        .content(move |_state, window, cx| {
            render_mc_version_popover_list(
                &versions,
                active_owned.as_deref(),
                mc_epoch,
                page_entity_pick.clone(),
                tokens,
                window,
                cx,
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

    popover_column(
        t!("downloads.community_filter_mc").to_string(),
        is_active,
        shell,
        tokens,
    )
}

/// 渲染加载器单选弹性抽屉列（带共享弹簧悬停滑块）。
pub(super) fn render_loader_popover_column(
    page: &DownloadsPage,
    options: &'static [FilterOption],
    active_loader: Option<&str>,
    tokens: ThemeTokens,
    cx: &mut Context<DownloadsPage>,
) -> impl IntoElement {
    let is_active = active_loader.is_some();
    let summary = active_loader
        .and_then(|val| options.iter().find(|opt| opt.value.eq_ignore_ascii_case(val)))
        .map(|opt| t!(opt.i18n_key).to_string())
        .unwrap_or_else(|| t!("downloads.community_all").to_string());
    let active_owned = active_loader.map(str::to_owned);
    let page_entity_toggle = cx.entity().clone();
    let page_entity_pick = cx.entity().clone();
    let loader_open = page.loader_popover_open;
    let loader_epoch = page.loader_popover_epoch;

    let popover = Popover::new("mr-loader-popover")
        .anchor(Anchor::TopLeft)
        .trigger_style(full_size_trigger_style())
        .open(loader_open)
        .on_open_change(move |open, _window, cx| {
            page_entity_toggle.update(cx, |this, cx| {
                if *open && !this.loader_popover_open {
                    this.loader_popover_epoch = this.loader_popover_epoch.wrapping_add(1);
                }
                this.loader_popover_open = *open;
                cx.notify();
            });
        })
        .trigger(build_dropdown_trigger(
            "mr-loader-popover-trigger",
            summary,
            loader_open,
            tokens,
        ))
        .content(move |_state, window, cx| {
            render_loader_popover_list(
                options,
                active_owned.as_deref(),
                loader_epoch,
                page_entity_pick.clone(),
                tokens,
                window,
                cx,
            )
        });

    popover_column(
        t!("downloads.community_filter_loader").to_string(),
        is_active,
        render_control_shell(is_active, tokens).child(popover),
        tokens,
    )
}

/// 渲染排序单选弹性抽屉列（带共享弹簧悬停滑块）。
pub(super) fn render_sort_popover_column(
    page: &DownloadsPage,
    active_sort: SearchSort,
    tokens: ThemeTokens,
    cx: &mut Context<DownloadsPage>,
) -> impl IntoElement {
    let is_active = active_sort != SearchSort::Relevance;
    let summary = COMMUNITY_SORT_OPTIONS
        .iter()
        .find(|(sort, _)| *sort == active_sort)
        .map(|(_, key)| t!(*key).to_string())
        .unwrap_or_else(|| t!("downloads.sort_relevance").to_string());
    let page_entity_toggle = cx.entity().clone();
    let page_entity_pick = cx.entity().clone();
    let sort_open = page.sort_popover_open;
    let sort_epoch = page.sort_popover_epoch;

    let popover = Popover::new("mr-sort-popover")
        .anchor(Anchor::TopRight)
        .trigger_style(full_size_trigger_style())
        .open(sort_open)
        .on_open_change(move |open, _window, cx| {
            page_entity_toggle.update(cx, |this, cx| {
                if *open && !this.sort_popover_open {
                    this.sort_popover_epoch = this.sort_popover_epoch.wrapping_add(1);
                }
                this.sort_popover_open = *open;
                cx.notify();
            });
        })
        .trigger(build_dropdown_trigger(
            "mr-sort-popover-trigger",
            summary,
            sort_open,
            tokens,
        ))
        .content(move |_state, window, cx| {
            render_sort_popover_list(
                active_sort,
                sort_epoch,
                page_entity_pick.clone(),
                tokens,
                window,
                cx,
            )
        });

    popover_column(
        t!("downloads.community_filter_sort").to_string(),
        is_active,
        render_control_shell(is_active, tokens).child(popover),
        tokens,
    )
}

/// 渲染支持多选勾选的分类筛选弹出列。
pub(super) fn render_category_multiselect_column(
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
    let cat_open = page.category_popover_open;
    let cat_epoch = page.category_popover_epoch;

    let popover = Popover::new("mr-category-multiselect-popover")
        .anchor(Anchor::TopLeft)
        .trigger_style(full_size_trigger_style())
        .open(cat_open)
        .on_open_change(move |open, _window, cx| {
            page_entity_toggle.update(cx, |this, cx| {
                if *open && !this.category_popover_open {
                    this.category_popover_epoch = this.category_popover_epoch.wrapping_add(1);
                }
                this.category_popover_open = *open;
                cx.notify();
            });
        })
        .trigger(build_dropdown_trigger(
            "mr-category-multiselect-trigger",
            summary,
            cat_open,
            tokens,
        ))
        .content(move |_state, window, cx| {
            render_category_popover_list(
                options,
                &active_categories,
                cat_epoch,
                page_entity_pick.clone(),
                tokens,
                window,
                cx,
            )
        });

    popover_column(
        t!("downloads.community_filter_category").to_string(),
        is_active,
        render_control_shell(is_active, tokens).child(popover),
        tokens,
    )
}

fn full_size_trigger_style() -> StyleRefinement {
    let mut style = StyleRefinement::default();
    style.size.width = Some(gpui_kit::relative(1.0).into());
    style.size.height = Some(gpui_kit::relative(1.0).into());
    style
}

fn build_dropdown_trigger(
    id: &'static str,
    summary: String,
    is_open: bool,
    tokens: ThemeTokens,
) -> Button {
    let chevron = if is_open {
        IconName::ChevronUp
    } else {
        IconName::ChevronDown
    };
    Button::new(id)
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
                    Icon::new(chevron)
                        .size(px(14.0))
                        .text_color(if is_open {
                            tokens.accent
                        } else {
                            tokens.text_muted
                        }),
                ),
        )
}

fn popover_column(
    label: String,
    is_active: bool,
    control: impl IntoElement,
    tokens: ThemeTokens,
) -> impl IntoElement {
    div()
        .flex_1()
        .min_w_0()
        .flex()
        .flex_col()
        .gap(px(4.0))
        .child(render_column_header(label, is_active, tokens))
        .child(control)
}

fn render_category_popover_list(
    options: &'static [FilterOption],
    selected: &[String],
    open_epoch: u64,
    page_entity: Entity<DownloadsPage>,
    tokens: ThemeTokens,
    window: &mut Window,
    cx: &mut App,
) -> gpui_kit::Div {
    let all_selected = selected.is_empty();
    let entity_all = page_entity.clone();
    let mut rows = Vec::with_capacity(options.len());
    for (idx, opt) in options.iter().enumerate() {
        let is_checked = selected.iter().any(|s| s == opt.value);
        let val_owned = opt.value.to_owned();
        let entity = page_entity.clone();
        rows.push(render_checkbox_option_row(
            ("mr-cat-opt", idx),
            t!(opt.i18n_key).to_string(),
            is_checked,
            tokens,
            window,
            cx,
            move |_, _window, cx| {
                let val = val_owned.clone();
                entity.update(cx, |this, cx| {
                    this.toggle_community_category(val, cx);
                });
            },
        ));
    }

    render_category_popover_shell(
        open_epoch,
        200.0,
        all_selected,
        move |_, _window, cx| {
            entity_all.update(cx, |this, cx| {
                this.clear_community_categories(cx);
            });
        },
        rows,
        tokens,
        window,
        cx,
    )
}

fn render_loader_popover_list(
    options: &'static [FilterOption],
    active: Option<&str>,
    open_epoch: u64,
    page_entity: Entity<DownloadsPage>,
    tokens: ThemeTokens,
    window: &mut Window,
    cx: &mut App,
) -> gpui_kit::Div {
    let all_selected = active.is_none();
    let entity_all = page_entity.clone();
    let items = options
        .iter()
        .map(|opt| {
            let is_selected = active.is_some_and(|val| val.eq_ignore_ascii_case(opt.value));
            let val_owned = opt.value.to_owned();
            let entity = page_entity.clone();
            (
                t!(opt.i18n_key).to_string(),
                is_selected,
                move |_: &gpui_kit::ClickEvent, _window: &mut Window, cx: &mut App| {
                    let picked = val_owned.clone();
                    entity.update(cx, |this, cx| {
                        this.apply_community_loader(Some(picked), cx);
                    });
                },
            )
        })
        .collect();

    render_spring_single_select_shell(
        "mr-loader",
        open_epoch,
        180.0,
        Some((
            all_selected,
            Box::new(move |_, _window, cx| {
                entity_all.update(cx, |this, cx| {
                    this.apply_community_loader(None, cx);
                });
            }),
        )),
        items,
        tokens,
        window,
        cx,
    )
}

fn render_sort_popover_list(
    active: SearchSort,
    open_epoch: u64,
    page_entity: Entity<DownloadsPage>,
    tokens: ThemeTokens,
    window: &mut Window,
    cx: &mut App,
) -> gpui_kit::Div {
    let items = COMMUNITY_SORT_OPTIONS
        .iter()
        .map(|(sort, key)| {
            let sort_val = *sort;
            let is_selected = active == sort_val;
            let entity = page_entity.clone();
            (
                t!(*key).to_string(),
                is_selected,
                move |_: &gpui_kit::ClickEvent, _window: &mut Window, cx: &mut App| {
                    entity.update(cx, |this, cx| {
                        this.apply_community_sort(sort_val, cx);
                    });
                },
            )
        })
        .collect();

    render_spring_single_select_shell(
        "mr-sort",
        open_epoch,
        180.0,
        None,
        items,
        tokens,
        window,
        cx,
    )
}

fn render_mc_version_popover_list(
    versions: &[String],
    active: Option<&str>,
    open_epoch: u64,
    page_entity: Entity<DownloadsPage>,
    tokens: ThemeTokens,
    window: &mut Window,
    cx: &mut App,
) -> gpui_kit::Div {
    let all_selected = active.is_none();
    let entity_all = page_entity.clone();
    let items = versions
        .iter()
        .map(|ver| {
            let is_selected = active == Some(ver.as_str());
            let ver_owned = ver.clone();
            let entity = page_entity.clone();
            (
                ver.clone(),
                is_selected,
                move |_: &gpui_kit::ClickEvent, window: &mut Window, cx: &mut App| {
                    let picked = ver_owned.clone();
                    entity.update(cx, |this, cx| {
                        this.apply_community_mc_version(Some(picked), window, cx);
                    });
                },
            )
        })
        .collect();

    render_spring_single_select_shell(
        "mr-mc",
        open_epoch,
        192.0,
        Some((
            all_selected,
            Box::new(move |_, window, cx| {
                entity_all.update(cx, |this, cx| {
                    this.apply_community_mc_version(None, window, cx);
                });
            }),
        )),
        items,
        tokens,
        window,
        cx,
    )
}

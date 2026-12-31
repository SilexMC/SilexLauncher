//! Modrinth 筛选栏弹出菜单控件：可手输 MC 版本组合框、加载器/排序弹性单选与分类多选弹出列表。

use std::sync::Arc;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::Input;
use gpui_kit::component::popover::Popover;
use gpui_kit::component::{Icon, Sizable as _};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Anchor, Context, FontWeight, IntoElement, ParentElement, StyleRefinement, Styled, div, px,
};
use rust_i18n::t;
use silex_content::modrinth::SearchSort;

use crate::features::community::core::FilterOption;
use crate::features::community::view::filters::popovers_panel::{
    PopoverListCtx, render_category_popover_list, render_loader_popover_list,
    render_mc_version_popover_list, render_sort_popover_list,
};
use crate::features::community::view::filters::{
    FILTER_CONTROL_HEIGHT, format_category_summary, render_column_header, render_control_shell,
};
use crate::features::community::view::{COMMUNITY_SORT_OPTIONS, CommunityView};
use crate::ui::theme::ThemeTokens;

/// 渲染支持手输与下拉选择的 Minecraft 版本组合框列。
pub(super) fn render_mc_combobox_column(
    page: &CommunityView,
    versions: Option<Arc<Vec<String>>>,
    active_mc: Option<String>,
    tokens: ThemeTokens,
    cx: &mut Context<CommunityView>,
) -> impl IntoElement {
    let is_active = active_mc.is_some();
    let page_entity_toggle = cx.entity();
    let page_entity_pick = cx.entity();

    let mc_open = page
        .popovers
        .is_open(crate::features::community::view::state::CommunityPopoverKind::McVersion);
    let mc_epoch = page
        .popovers
        .epoch(crate::features::community::view::state::CommunityPopoverKind::McVersion);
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
                this.popovers.set_open(
                    crate::features::community::view::state::CommunityPopoverKind::McVersion,
                    *open,
                );
                cx.notify();
            });
        })
        .trigger(
            Button::new("mr-mc-dropdown-trigger")
                .ghost()
                .xsmall()
                .h(px(26.0))
                .w(px(26.0))
                .child(Icon::new(mc_chevron).size(px(14.0)).text_color(if mc_open {
                    tokens.accent
                } else {
                    tokens.text_muted
                })),
        )
        .content(move |_state, window, cx| {
            let slice = versions.as_deref().map(Vec::as_slice).unwrap_or(&[]);
            render_mc_version_popover_list(
                slice,
                active_mc.as_deref(),
                PopoverListCtx {
                    open_epoch: mc_epoch,
                    page_entity: page_entity_pick.clone(),
                    tokens,
                },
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
    page: &CommunityView,
    options: &'static [FilterOption],
    active_loader: Option<String>,
    tokens: ThemeTokens,
    cx: &mut Context<CommunityView>,
) -> impl IntoElement {
    let is_active = active_loader.is_some();
    let summary = active_loader
        .as_deref()
        .and_then(|val| {
            options
                .iter()
                .find(|opt| opt.value.eq_ignore_ascii_case(val))
        })
        .map(|opt| t!(opt.i18n_key).to_string())
        .unwrap_or_else(|| t!("downloads.community_all").to_string());
    let page_entity_toggle = cx.entity();
    let page_entity_pick = cx.entity();
    let loader_open = page
        .popovers
        .is_open(crate::features::community::view::state::CommunityPopoverKind::Loader);
    let loader_epoch = page
        .popovers
        .epoch(crate::features::community::view::state::CommunityPopoverKind::Loader);

    let popover = Popover::new("mr-loader-popover")
        .anchor(Anchor::TopLeft)
        .trigger_style(full_size_trigger_style())
        .open(loader_open)
        .on_open_change(move |open, _window, cx| {
            page_entity_toggle.update(cx, |this, cx| {
                this.popovers.set_open(
                    crate::features::community::view::state::CommunityPopoverKind::Loader,
                    *open,
                );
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
                active_loader.as_deref(),
                PopoverListCtx {
                    open_epoch: loader_epoch,
                    page_entity: page_entity_pick.clone(),
                    tokens,
                },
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
    page: &CommunityView,
    active_sort: SearchSort,
    tokens: ThemeTokens,
    cx: &mut Context<CommunityView>,
) -> impl IntoElement {
    let is_active = active_sort != SearchSort::Relevance;
    let summary = COMMUNITY_SORT_OPTIONS
        .iter()
        .find(|(sort, _)| *sort == active_sort)
        .map(|(_, key)| t!(*key).to_string())
        .unwrap_or_else(|| t!("downloads.sort_relevance").to_string());
    let page_entity_toggle = cx.entity();
    let page_entity_pick = cx.entity();
    let sort_open = page
        .popovers
        .is_open(crate::features::community::view::state::CommunityPopoverKind::Sort);
    let sort_epoch = page
        .popovers
        .epoch(crate::features::community::view::state::CommunityPopoverKind::Sort);

    let popover = Popover::new("mr-sort-popover")
        .anchor(Anchor::TopRight)
        .trigger_style(full_size_trigger_style())
        .open(sort_open)
        .on_open_change(move |open, _window, cx| {
            page_entity_toggle.update(cx, |this, cx| {
                this.popovers.set_open(
                    crate::features::community::view::state::CommunityPopoverKind::Sort,
                    *open,
                );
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
                &page_entity_pick,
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
    page: &CommunityView,
    options: &'static [FilterOption],
    active_categories: Vec<String>,
    tokens: ThemeTokens,
    cx: &mut Context<CommunityView>,
) -> impl IntoElement {
    let is_active = !active_categories.is_empty();
    let summary = format_category_summary(options, &active_categories);
    let page_entity_toggle = cx.entity();
    let page_entity_pick = cx.entity();
    let cat_open = page
        .popovers
        .is_open(crate::features::community::view::state::CommunityPopoverKind::Category);
    let cat_epoch = page
        .popovers
        .epoch(crate::features::community::view::state::CommunityPopoverKind::Category);

    let popover = Popover::new("mr-category-multiselect-popover")
        .anchor(Anchor::TopLeft)
        .trigger_style(full_size_trigger_style())
        .open(cat_open)
        .on_open_change(move |open, _window, cx| {
            page_entity_toggle.update(cx, |this, cx| {
                this.popovers.set_open(
                    crate::features::community::view::state::CommunityPopoverKind::Category,
                    *open,
                );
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
                PopoverListCtx {
                    open_epoch: cat_epoch,
                    page_entity: page_entity_pick.clone(),
                    tokens,
                },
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
                .child(Icon::new(chevron).size(px(14.0)).text_color(if is_open {
                    tokens.accent
                } else {
                    tokens.text_muted
                })),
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

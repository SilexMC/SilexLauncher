//! Modrinth 筛选栏弹出菜单控件：可手输 MC 版本组合框与分类多选弹出列表。

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::Input;
use gpui_kit::component::popover::Popover;
use gpui_kit::component::{Icon, Sizable as _};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Anchor, Context, Entity, FontWeight, IntoElement, ParentElement, StyleRefinement, Styled, div,
    px,
};
use rust_i18n::t;

use crate::pages::downloads::DownloadsPage;
use crate::pages::downloads::community::filters::popover_list::{
    render_option_row, render_popover_shell,
};
use crate::pages::downloads::community::filters::{
    FILTER_CONTROL_HEIGHT, format_category_summary, render_column_header, render_control_shell,
};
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

    popover_column(
        t!("downloads.community_filter_mc").to_string(),
        is_active,
        shell,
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

    popover_column(
        t!("downloads.community_filter_category").to_string(),
        is_active,
        render_control_shell(is_active, tokens).child(popover),
        tokens,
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
    page_entity: Entity<DownloadsPage>,
    tokens: ThemeTokens,
) -> gpui_kit::Div {
    let all_selected = selected.is_empty();
    let entity_all = page_entity.clone();
    let rows = options
        .iter()
        .enumerate()
        .map(|(idx, opt)| {
            let is_checked = selected.iter().any(|s| s == opt.value);
            let val_owned = opt.value.to_owned();
            let entity = page_entity.clone();
            render_option_row(
                ("mr-cat-opt", idx),
                t!(opt.i18n_key).to_string(),
                is_checked,
                true,
                tokens,
                move |_, _window, cx| {
                    let val = val_owned.clone();
                    entity.update(cx, |this, cx| {
                        this.toggle_community_category(val, cx);
                    });
                },
            )
        })
        .collect();

    render_popover_shell(
        200.0,
        "mr-cat-multi-scroll",
        all_selected,
        ("mr-cat-opt-all", 0usize),
        move |_, _window, cx| {
            entity_all.update(cx, |this, cx| {
                this.clear_community_categories(cx);
            });
        },
        rows,
        tokens,
    )
}

fn render_mc_version_popover_list(
    versions: &[String],
    active: Option<&str>,
    page_entity: Entity<DownloadsPage>,
    tokens: ThemeTokens,
) -> gpui_kit::Div {
    let all_selected = active.is_none();
    let entity_all = page_entity.clone();
    let rows = versions
        .iter()
        .enumerate()
        .map(|(idx, ver)| {
            let is_selected = active == Some(ver.as_str());
            let ver_owned = ver.clone();
            let entity = page_entity.clone();
            render_option_row(
                ("mr-mc-opt", idx),
                ver.clone(),
                is_selected,
                false,
                tokens,
                move |_, window, cx| {
                    let picked = ver_owned.clone();
                    entity.update(cx, |this, cx| {
                        this.apply_community_mc_version(Some(picked), window, cx);
                    });
                },
            )
        })
        .collect();

    render_popover_shell(
        192.0,
        "mr-mc-version-scroll",
        all_selected,
        ("mr-mc-opt-all", 0usize),
        move |_, window, cx| {
            entity_all.update(cx, |this, cx| {
                this.apply_community_mc_version(None, window, cx);
            });
        },
        rows,
        tokens,
    )
}

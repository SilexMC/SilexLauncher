//! Modrinth 筛选栏弹出菜单面板内容：分类多选、加载器、排序与 MC 版本列表构建器。

use gpui_kit::{App, Div, Entity, Window};
use rust_i18n::t;
use silex_content::modrinth::SearchSort;

use crate::features::community::core::FilterOption;
use crate::features::community::view::filters::popover_list::{
    SingleSelectPopoverProps, render_spring_single_select_shell,
};
use crate::features::community::view::filters::popover_list_rows::{
    CategoryPopoverProps, CheckboxOptionRowProps, render_category_popover_shell,
    render_checkbox_option_row,
};
use crate::features::community::view::{COMMUNITY_SORT_OPTIONS, CommunityView};
use crate::ui::theme::ThemeTokens;

pub(super) fn render_category_popover_list(
    options: &'static [FilterOption],
    selected: &[String],
    open_epoch: u64,
    page_entity: Entity<CommunityView>,
    tokens: ThemeTokens,
    window: &mut Window,
    cx: &mut App,
) -> Div {
    let all_selected = selected.is_empty();
    let entity_all = page_entity.clone();
    let mut rows = Vec::with_capacity(options.len());
    for (idx, opt) in options.iter().enumerate() {
        let is_checked = selected.iter().any(|s| s == opt.value);
        let val_owned = opt.value.to_owned();
        let entity = page_entity.clone();
        rows.push(render_checkbox_option_row(
            CheckboxOptionRowProps {
                id: ("mr-cat-opt", idx),
                label: t!(opt.i18n_key).to_string(),
                active: is_checked,
                tokens,
                on_click: move |_: &gpui_kit::ClickEvent, _window: &mut Window, cx: &mut App| {
                    let val = val_owned.clone();
                    entity.update(cx, |this, cx| {
                        this.toggle_community_category(val, cx);
                    });
                },
            },
            window,
            cx,
        ));
    }

    render_category_popover_shell(
        CategoryPopoverProps {
            open_epoch,
            width: 200.0,
            all_selected,
            on_clear: move |_: &gpui_kit::ClickEvent, _window: &mut Window, cx: &mut App| {
                entity_all.update(cx, |this, cx| {
                    this.clear_community_categories(cx);
                });
            },
            rows,
            tokens,
        },
        window,
        cx,
    )
}

pub(super) fn render_loader_popover_list(
    options: &'static [FilterOption],
    active: Option<&str>,
    open_epoch: u64,
    page_entity: Entity<CommunityView>,
    tokens: ThemeTokens,
    window: &mut Window,
    cx: &mut App,
) -> Div {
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
        SingleSelectPopoverProps {
            id_prefix: "mr-loader",
            open_epoch,
            width: 180.0,
            all_row: Some((
                all_selected,
                Box::new(move |_, _window, cx| {
                    entity_all.update(cx, |this, cx| {
                        this.apply_community_loader(None, cx);
                    });
                }),
            )),
            items,
            tokens,
        },
        window,
        cx,
    )
}

pub(super) fn render_sort_popover_list(
    active: SearchSort,
    open_epoch: u64,
    page_entity: Entity<CommunityView>,
    tokens: ThemeTokens,
    window: &mut Window,
    cx: &mut App,
) -> Div {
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
        SingleSelectPopoverProps {
            id_prefix: "mr-sort",
            open_epoch,
            width: 180.0,
            all_row: None,
            items,
            tokens,
        },
        window,
        cx,
    )
}

pub(super) fn render_mc_version_popover_list(
    versions: &[String],
    active: Option<&str>,
    open_epoch: u64,
    page_entity: Entity<CommunityView>,
    tokens: ThemeTokens,
    window: &mut Window,
    cx: &mut App,
) -> Div {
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
        SingleSelectPopoverProps {
            id_prefix: "mr-mc",
            open_epoch,
            width: 192.0,
            all_row: Some((
                all_selected,
                Box::new(move |_, window, cx| {
                    entity_all.update(cx, |this, cx| {
                        this.apply_community_mc_version(None, window, cx);
                    });
                }),
            )),
            items,
            tokens,
        },
        window,
        cx,
    )
}

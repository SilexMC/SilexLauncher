//! 实例库磁贴网格视图（搜索栏、排序切换、外部导入入口与正方形实例磁贴）。

use gpui_kit::assets::IconName;
use gpui_kit::component::Icon;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::Input;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, ExternalPaths, FontWeight, InteractiveElement, IntoElement, ParentElement,
    SharedString, StatefulInteractiveElement, Styled, Window, div, px,
};
use rust_i18n::t;
use silex_core::instance::InstanceRecord;

use crate::app::{AppState, NavRoute, ToastKind};
use crate::features::instances::core::{
    InstanceSort, InstanceStoreState, actions as version_actions, format_play_time_minutes,
    loader_kind_label,
};
use crate::features::instances::panels::import_panel;
use crate::features::instances::{InstancesPage, render_instance_avatar};
use crate::ui::theme::{LayoutTokens, SilexTheme};
use crate::ui::widgets::motion::{accordion_progress, stagger_entrance};
use crate::ui::widgets::{DropOverlay, StatusBadge, Tone};

/// 渲染实例库顶栏、可选导入面板与正方形磁贴网格。
pub(crate) fn render_instance_grid(
    page: &InstancesPage,
    window: &mut Window,
    cx: &mut Context<InstancesPage>,
) -> impl IntoElement {
    let tokens = SilexTheme::tokens(cx);
    let (sort, tiles): (InstanceSort, Vec<AnyElement>) = {
        let versions = crate::features::instances::InstanceStoreGlobal::entity(cx).read(cx);
        let active_id = versions.active_instance().map(|i| i.manifest.id.as_str());
        let tiles = versions
            .filtered_instances()
            .into_iter()
            .enumerate()
            .map(|(idx, inst)| {
                let is_active = active_id == Some(inst.manifest.id.as_str());
                render_instance_tile(idx, inst, is_active, tokens).into_any_element()
            })
            .collect();
        (versions.sort, tiles)
    };
    let import_open = page.import_panel.draft.open;
    let import_progress =
        accordion_progress("inst-import-popover-progress", import_open, window, cx);
    let show_import_popover = import_open || import_progress > 0.01;
    let is_empty = tiles.is_empty();
    let has_active_drag = cx.has_active_drag();

    div()
        .id("versions-grid-dropzone")
        .group("versions-grid-dropzone")
        .relative()
        .flex_1()
        .min_h_0()
        .w_full()
        .flex()
        .flex_col()
        .on_drag_move::<ExternalPaths>(|_, window, _| {
            window.refresh();
        })
        .on_drop(cx.listener(|this, external: &ExternalPaths, _, cx| {
            handle_grid_external_drop(this, external.paths(), cx);
        }))
        .child(
            div()
                .id("versions-grid-page")
                .flex_1()
                .min_h_0()
                .w_full()
                .overflow_y_scroll()
                .px(px(28.0))
                .py(px(16.0))
                .flex()
                .flex_col()
                .gap(px(12.0))
                .child(render_grid_header(page, sort, cx))
                .when(is_empty, |col| col.child(render_empty_instances(cx)))
                .when(!is_empty, |col| {
                    col.child(div().flex().flex_row().flex_wrap().gap(px(12.0)).children(
                        tiles.into_iter().enumerate().map(|(idx, tile)| {
                            let (opacity, offset_y) =
                                stagger_entrance("inst-tile", idx, 38, 10.0, window, cx);
                            div().relative().top(offset_y).opacity(opacity).child(tile)
                        }),
                    ))
                }),
        )
        .when(show_import_popover, |root| {
            root.child(import_panel::render_import_popover(
                page,
                import_open,
                import_progress,
                cx,
            ))
        })
        .when(has_active_drag, |root| {
            root.child(DropOverlay::new(
                "versions-grid-dropzone",
                IconName::Package,
                t!("versions.drop_mrpack_title").to_string(),
                t!("versions.drop_mrpack_desc").to_string(),
                tokens,
            ))
        })
}

/// 处理拖入实例页的外部文件：筛选 `.mrpack` / `.zip` 整合包并直接提交后台全自动导入。
fn handle_grid_external_drop(
    page: &mut InstancesPage,
    paths: &[std::path::PathBuf],
    cx: &mut Context<InstancesPage>,
) {
    let valid_packs: Vec<std::path::PathBuf> = paths
        .iter()
        .filter(|path| {
            path.extension()
                .and_then(|ext| ext.to_str())
                .is_some_and(|ext| {
                    ext.eq_ignore_ascii_case("mrpack") || ext.eq_ignore_ascii_case("zip")
                })
        })
        .cloned()
        .collect();

    if valid_packs.is_empty() {
        AppState::push_toast(
            cx,
            ToastKind::Warning,
            t!("versions.import_mrpack_invalid_ext").to_string(),
        );
        return;
    }

    if page.import_panel.draft.open {
        page.import_panel.draft.open = false;
        cx.notify();
    }

    for pack_path in valid_packs {
        AppState::import_mrpack(cx, pack_path, None);
    }
}

fn render_empty_instances(cx: &mut Context<InstancesPage>) -> impl IntoElement {
    let tokens = SilexTheme::tokens(cx);

    div()
        .flex_1()
        .w_full()
        .min_h(px(260.0))
        .pb(px(40.0))
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap(px(16.0))
        .child(
            div()
                .size(px(64.0))
                .flex()
                .items_center()
                .justify_center()
                .rounded(LayoutTokens::radius_card())
                .bg(tokens.surface_item)
                .child(
                    Icon::new(IconName::Boxes)
                        .size(px(32.0))
                        .text_color(tokens.text_muted),
                ),
        )
        .child(
            div()
                .text_size(px(18.0))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(tokens.text_strong)
                .child(t!("versions.empty_title").to_string()),
        )
}

fn render_grid_header(
    page: &InstancesPage,
    sort: InstanceSort,
    cx: &mut Context<InstancesPage>,
) -> impl IntoElement {
    let tokens = SilexTheme::tokens(cx);
    let sort_label = match sort {
        InstanceSort::LastPlayed => t!("versions.sort_last_played").to_string(),
        InstanceSort::Name => t!("versions.sort_name").to_string(),
    };

    div()
        .flex()
        .flex_col()
        .gap(px(10.0))
        .child(
            div()
                .text_size(px(20.0))
                .font_weight(FontWeight::BOLD)
                .text_color(tokens.text_strong)
                .child(t!("versions.title").to_string()),
        )
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .gap(px(10.0))
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .flex_wrap()
                        .items_center()
                        .gap(px(10.0))
                        .child(
                            div()
                                .w(px(220.0))
                                .h(px(32.0))
                                .px(px(11.0))
                                .rounded(LayoutTokens::radius_sm())
                                .bg(tokens.surface_input)
                                .border_1()
                                .border_color(tokens.border_card)
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(8.0))
                                .child(
                                    Icon::new(IconName::Search)
                                        .size(px(14.0))
                                        .text_color(tokens.text_muted),
                                )
                                .child(
                                    div().flex_1().min_w_0().child(
                                        Input::new(&page.search.instances)
                                            .appearance(false)
                                            .bordered(false)
                                            .focus_bordered(false),
                                    ),
                                ),
                        )
                        .child(
                            div()
                                .id("versions-toggle-sort")
                                .h(px(32.0))
                                .px(px(12.0))
                                .rounded(LayoutTokens::radius_sm())
                                .bg(tokens.surface_card)
                                .border_1()
                                .border_color(tokens.border_card)
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(7.0))
                                .text_size(px(13.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(tokens.text_primary)
                                .cursor_pointer()
                                .hover(move |s| {
                                    s.bg(tokens.surface_item_hover)
                                        .border_color(tokens.border_strong)
                                        .text_color(tokens.text_strong)
                                })
                                .on_click(|_, _, cx| {
                                    let versions =
                                        crate::features::instances::InstanceStoreGlobal::entity(cx);
                                    versions.update(cx, InstanceStoreState::toggle_sort);
                                })
                                .child(Icon::new(IconName::ArrowUpDown).size(px(14.0)))
                                .child(sort_label),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(8.0))
                        .child(
                            Button::new("versions-import-instance")
                                .h(px(32.0))
                                .icon(IconName::Upload)
                                .label(t!("versions.import_instance").to_string())
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.import_panel.draft.open = !this.import_panel.draft.open;
                                    cx.notify();
                                })),
                        )
                        .child(
                            Button::new("versions-new-instance")
                                .primary()
                                .h(px(32.0))
                                .icon(IconName::Plus)
                                .label(t!("versions.new_instance").to_string())
                                .on_click(|_, _, cx| AppState::set_route(cx, NavRoute::Downloads)),
                        ),
                ),
        )
}

fn render_instance_tile(
    idx: usize,
    inst: &InstanceRecord,
    is_active: bool,
    tokens: crate::ui::theme::ThemeTokens,
) -> impl IntoElement + use<> {
    let inst_id = SharedString::new(&inst.manifest.id);
    let loader_badge = loader_kind_label(inst.manifest.loader.kind);
    let badge_text = loader_badge
        .map(str::to_owned)
        .unwrap_or_else(|| t!("versions.loader_vanilla").to_string());
    let play_time = format_play_time_minutes(inst.manifest.play_time_secs);
    let meta_text = if play_time.is_empty() {
        SharedString::new(&inst.manifest.mc_version)
    } else {
        format!("{} · {play_time}", inst.manifest.mc_version).into()
    };

    div()
        .id(("inst-tile", idx))
        .w(px(160.0))
        .p(px(10.0))
        .rounded(px(12.0))
        .bg(if is_active {
            tokens.surface_card_elevated
        } else {
            tokens.surface_card
        })
        .border_1()
        .border_color(if is_active {
            tokens.accent
        } else {
            tokens.border_card
        })
        .shadow(tokens.shadow_card())
        .flex()
        .flex_col()
        .gap(px(8.0))
        .cursor_pointer()
        .hover(move |s| {
            s.bg(tokens.surface_card_hover).border_color(if is_active {
                tokens.accent
            } else {
                tokens.border_strong
            })
        })
        .on_click(move |_, _, cx| {
            version_actions::open_instance_detail(cx, inst_id.to_string());
        })
        .child(
            div()
                .w_full()
                .h(px(102.0))
                .flex()
                .items_center()
                .justify_center()
                .child(render_instance_avatar(inst, 96.0, 12.0)),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(3.0))
                .px(px(2.0))
                .child(
                    div()
                        .text_size(px(13.5))
                        .font_weight(FontWeight::BOLD)
                        .text_color(tokens.text_strong)
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .child(inst.manifest.name.clone()),
                )
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap(px(6.0))
                        .child(
                            div()
                                .text_size(px(11.5))
                                .text_color(tokens.text_muted)
                                .child(meta_text),
                        )
                        .child(
                            StatusBadge::new(badge_text).tone(if loader_badge.is_some() {
                                Tone::Accent
                            } else {
                                Tone::Neutral
                            }),
                        ),
                ),
        )
}

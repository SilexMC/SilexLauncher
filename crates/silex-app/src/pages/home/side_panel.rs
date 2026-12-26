//! 主页右侧 38% 最近实例切卡面板（`side-panel-card`）。

use gpui_kit::{
    App, FontWeight, InteractiveElement, IntoElement, ParentElement, StatefulInteractiveElement,
    Styled, div, px,
};
use rust_i18n::t;

use crate::components::{PixelBlock, PixelBlockKind};
use crate::state::instances::loader_badge_label;
use crate::state::{AppState, NavRoute};
use crate::theme::{LayoutTokens, SilexTheme};

struct SideInstanceRow {
    id: String,
    name: String,
    mc_version: String,
    loader_badge: Option<String>,
}

/// 渲染右侧上部最近实例快捷切卡面板。
pub(crate) fn render_side_panel(cx: &App) -> impl IntoElement {
    let tokens = SilexTheme::tokens(cx);
    let versions = cx.global::<AppState>().instances.read(cx);
    let active_id = versions.active_instance().map(|i| i.manifest.id.clone());
    let instances: Vec<SideInstanceRow> = versions
        .instances
        .iter()
        .map(|i| SideInstanceRow {
            id: i.manifest.id.clone(),
            name: i.manifest.name.clone(),
            mc_version: i.manifest.mc_version.clone(),
            loader_badge: loader_badge_label(&i.manifest.loader),
        })
        .collect();

    div()
        .flex_1()
        .min_h_0()
        .p(px(18.0))
        .bg(tokens.surface_card)
        .border_1()
        .border_color(tokens.border_card)
        .rounded(LayoutTokens::radius_hero())
        .shadow(tokens.shadow_card())
        .flex()
        .flex_col()
        .gap(px(12.0))
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .text_size(px(13.5))
                        .font_weight(FontWeight::BOLD)
                        .text_color(tokens.text_strong)
                        .child(t!("home.switch_instance").to_string()),
                )
                .child(
                    div()
                        .id("home-side-all-instances")
                        .h(px(26.0))
                        .px(px(8.0))
                        .rounded(LayoutTokens::radius_xs())
                        .flex()
                        .items_center()
                        .text_size(px(12.0))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(tokens.text_secondary)
                        .cursor_pointer()
                        .hover(move |s| {
                            s.bg(tokens.surface_item_hover)
                                .text_color(tokens.text_strong)
                        })
                        .on_click(|_, _, cx| {
                            AppState::set_route(cx, NavRoute::Instances);
                        })
                        .child(t!("home.all_instances").to_string()),
                ),
        )
        .child(render_instance_list(cx, &instances, active_id.as_deref()))
}

fn render_instance_list(
    cx: &App,
    instances: &[SideInstanceRow],
    active_id: Option<&str>,
) -> impl IntoElement {
    let tokens = SilexTheme::tokens(cx);

    let list = div()
        .id("home-quick-instance-list")
        .flex_1()
        .min_h_0()
        .overflow_y_scroll()
        .flex()
        .flex_col()
        .gap(px(8.0));

    if instances.is_empty() {
        return list.justify_center().items_center().child(
            div()
                .text_size(px(12.5))
                .text_color(tokens.text_muted)
                .child(t!("common.empty").to_string()),
        );
    }

    list.children(instances.iter().enumerate().map(|(idx, row)| {
        render_instance_row(idx, row, active_id == Some(row.id.as_str()), tokens)
    }))
}

fn render_instance_row(
    idx: usize,
    row: &SideInstanceRow,
    is_active: bool,
    tokens: crate::theme::ThemeTokens,
) -> impl IntoElement {
    let select_id = row.id.clone();
    let meta = match &row.loader_badge {
        Some(badge) => format!("{} · {badge}", row.mc_version),
        None => format!("{} · {}", row.mc_version, t!("versions.loader_vanilla")),
    };

    div()
        .id(("home-quick-inst", idx))
        .w_full()
        .px(px(12.0))
        .py(px(10.0))
        .rounded(px(10.0))
        .border_1()
        .border_color(if is_active {
            tokens.accent
        } else {
            tokens.border_subtle
        })
        .bg(if is_active {
            tokens.accent_soft
        } else {
            tokens.surface_item
        })
        .flex()
        .flex_row()
        .items_center()
        .gap(px(12.0))
        .cursor_pointer()
        .hover(move |s| {
            s.bg(if is_active {
                tokens.accent_soft
            } else {
                tokens.surface_item_hover
            })
            .border_color(if is_active {
                tokens.accent
            } else {
                tokens.border_strong
            })
        })
        .on_click(move |_, _, cx| {
            let versions = cx.global::<AppState>().instances.clone();
            versions.update(cx, |state, cx| {
                state.select_instance(select_id.clone(), cx);
            });
            let community = cx.global::<AppState>().community.clone();
            community.update(cx, |state, cx| {
                state.set_target_instance(Some(select_id.clone()), cx);
            });
        })
        .child(PixelBlock::new(PixelBlockKind::from_seed(&row.id), 36.0).rounded(px(6.0)))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(2.0))
                .child(
                    div()
                        .text_size(px(13.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(tokens.text_strong)
                        .child(row.name.clone()),
                )
                .child(
                    div()
                        .text_size(px(11.5))
                        .text_color(tokens.text_muted)
                        .child(meta),
                ),
        )
}

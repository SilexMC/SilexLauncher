//! 主页右侧 38% 最近实例切卡面板（`side-panel-card`）。

use gpui_kit::assets::IconName;
use gpui_kit::component::Icon;
use gpui_kit::{
    App, FontWeight, InteractiveElement, IntoElement, ParentElement, StatefulInteractiveElement,
    Styled, div, px,
};
use rust_i18n::t;

use crate::state::{AppState, NavRoute};
use crate::theme::{LayoutTokens, SilexTheme};

/// 渲染右侧上部最近实例快捷切卡面板。
pub(crate) fn render_side_panel(cx: &App) -> impl IntoElement {
    let tokens = SilexTheme::tokens(cx);
    let versions = cx.global::<AppState>().versions.read(cx);
    let active_id = versions.active_instance().map(|i| i.id.clone());
    let instances: Vec<(String, u32, bool)> = versions
        .instances
        .iter()
        .map(|i| (i.id.clone(), i.required_java_major, i.isolated))
        .collect();

    div()
        .flex_1()
        .min_h_0()
        .p(px(18.0))
        .bg(tokens.surface_card)
        .border_1()
        .border_color(tokens.border_card)
        .rounded(LayoutTokens::radius_hero())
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
                            AppState::set_route(cx, NavRoute::Versions);
                        })
                        .child(t!("home.all_instances").to_string()),
                ),
        )
        .child(render_instance_list(cx, &instances, active_id.as_deref()))
        .child(
            div()
                .id("home-install-new-btn")
                .w_full()
                .h(px(LayoutTokens::CONTROL_H))
                .rounded(LayoutTokens::radius_sm())
                .border_1()
                .border_color(tokens.border_subtle)
                .bg(tokens.surface_item)
                .flex()
                .flex_row()
                .items_center()
                .justify_center()
                .gap(px(6.0))
                .text_size(px(12.5))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(tokens.text_primary)
                .cursor_pointer()
                .hover(move |s| {
                    s.bg(tokens.surface_item_hover)
                        .border_color(tokens.border_strong)
                        .text_color(tokens.text_strong)
                })
                .on_click(|_, _, cx| {
                    AppState::set_route(cx, NavRoute::Downloads);
                })
                .child(
                    Icon::new(IconName::Plus)
                        .size(px(14.0))
                        .text_color(tokens.accent),
                )
                .child(t!("home.install_new").to_string()),
        )
}

fn render_instance_list(
    cx: &App,
    instances: &[(String, u32, bool)],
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

    list.children(
        instances
            .iter()
            .enumerate()
            .map(|(idx, (id, java_major, isolated))| {
                let is_active = active_id == Some(id.as_str());
                let select_id = id.clone();
                let meta = format!(
                    "Java {} · {}",
                    java_major,
                    if *isolated {
                        t!("home.isolated_badge")
                    } else {
                        t!("home.shared_badge")
                    }
                );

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
                        let versions = cx.global::<AppState>().versions.clone();
                        versions.update(cx, |state, cx| {
                            state.select_instance(select_id.clone(), cx);
                        });
                    })
                    .child(
                        div()
                            .size(px(34.0))
                            .flex_shrink_0()
                            .rounded(LayoutTokens::radius_sm())
                            .bg(if is_active {
                                tokens.surface_card
                            } else {
                                tokens.surface_card_elevated
                            })
                            .border_1()
                            .border_color(tokens.border_subtle)
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(Icon::new(IconName::Box).size(px(16.0)).text_color(
                                if is_active {
                                    tokens.accent
                                } else {
                                    tokens.text_secondary
                                },
                            )),
                    )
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
                                    .child(id.clone()),
                            )
                            .child(
                                div()
                                    .text_size(px(11.5))
                                    .text_color(tokens.text_muted)
                                    .child(meta),
                            ),
                    )
            }),
    )
}

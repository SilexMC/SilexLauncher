//! 顶部一体化胶囊标题导航栏（高 `56px`）。
//!
//! 1:1 对照冻结原型 `DesignPrototype/src/components/topHeader.ts`：
//! 左侧几何燧石徽标与版本标识 + 视觉居中 4 项纯净二字导航胶囊 +
//! 右侧独立日志窗快捷钮、当前玩家头像胶囊与极简窗口三键。

use gpui_kit::assets::IconName;
use gpui_kit::component::Icon;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, FontWeight, InteractiveElement, IntoElement, ParentElement, SharedString,
    StatefulInteractiveElement, Styled, WindowControlArea, div, px,
};
use rust_i18n::t;

use crate::components::{PillNavItem, TopNavTrack};
use crate::state::{AppState, LaunchPhase, NavRoute};
use crate::theme::{LayoutTokens, SilexTheme};

/// 渲染 56px 顶部一体化胶囊标题导航栏。
pub(crate) fn render_top_header(cx: &App) -> impl IntoElement {
    let tokens = SilexTheme::tokens(cx);
    let app_state = cx.global::<AppState>();
    let active_route = app_state.route;
    let log_open = app_state.log_window.is_some();
    let game_running = matches!(
        app_state.versions.read(cx).launch_phase,
        LaunchPhase::Running
    );
    let account_state = app_state.accounts.read(cx);
    let account_menu_open = account_state.menu_open;
    let account_name: SharedString = account_state
        .active_account()
        .map(|a| a.username.clone())
        .unwrap_or_else(|| t!("accounts.guest").to_string())
        .into();

    div()
        .h(px(LayoutTokens::HEADER_H))
        .w_full()
        .flex_shrink_0()
        .px(px(16.0))
        .bg(tokens.bg_header)
        .border_b_1()
        .border_color(tokens.border_subtle)
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .gap(px(12.0))
        .window_control_area(WindowControlArea::Drag)
        .child(render_brand_area(cx))
        .child(render_center_nav(active_route))
        .child(render_right_controls(
            cx,
            log_open,
            game_running,
            account_menu_open,
            account_name,
        ))
}

fn render_brand_area(cx: &App) -> impl IntoElement {
    let tokens = SilexTheme::tokens(cx);

    div()
        .id("header-brand")
        .flex()
        .flex_row()
        .items_center()
        .gap(px(8.0))
        .cursor_pointer()
        .on_click(|_, _, cx| {
            AppState::set_route(cx, NavRoute::Home);
        })
        .child(
            Icon::new(IconName::Hexagon)
                .size(px(19.0))
                .text_color(tokens.accent),
        )
        .child(
            div()
                .text_size(px(15.0))
                .font_weight(FontWeight::BOLD)
                .text_color(tokens.text_strong)
                .child(t!("app.brand").to_string()),
        )
        .child(
            div()
                .px(px(6.0))
                .py(px(1.0))
                .rounded(LayoutTokens::radius_xs())
                .bg(tokens.accent_soft)
                .text_size(px(10.5))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(tokens.accent)
                .child(t!("app.version_tag").to_string()),
        )
}

fn render_center_nav(active_route: NavRoute) -> impl IntoElement {
    let routes = [
        ("nav-home", NavRoute::Home, t!("nav.home").to_string()),
        (
            "nav-versions",
            NavRoute::Versions,
            t!("nav.versions").to_string(),
        ),
        (
            "nav-downloads",
            NavRoute::Downloads,
            t!("nav.downloads").to_string(),
        ),
        (
            "nav-settings",
            NavRoute::Settings,
            t!("nav.settings").to_string(),
        ),
    ];

    let items = routes
        .into_iter()
        .map(|(id, route, label)| {
            PillNavItem::new(id, label)
                .active(active_route == route)
                .on_click(move |_, _, cx| {
                    AppState::set_route(cx, route);
                })
        })
        .collect();

    TopNavTrack::new(items)
}

fn render_right_controls(
    cx: &App,
    log_open: bool,
    game_running: bool,
    account_menu_open: bool,
    account_name: SharedString,
) -> impl IntoElement {
    let tokens = SilexTheme::tokens(cx);

    div()
        .flex()
        .flex_row()
        .items_center()
        .justify_end()
        .gap(px(6.0))
        .child(render_log_button(cx, log_open, game_running))
        .child(render_account_pill(cx, account_menu_open, account_name))
        .child(
            div()
                .w(px(1.0))
                .h(px(18.0))
                .mx(px(4.0))
                .bg(tokens.border_subtle),
        )
        .child(render_window_controls(cx))
}

fn render_log_button(cx: &App, log_open: bool, game_running: bool) -> impl IntoElement {
    let tokens = SilexTheme::tokens(cx);

    div()
        .id("header-log-btn")
        .relative()
        .size(px(32.0))
        .flex()
        .items_center()
        .justify_center()
        .rounded(LayoutTokens::radius_sm())
        .border_1()
        .border_color(if log_open {
            tokens.accent
        } else {
            gpui_kit::transparent_black()
        })
        .bg(if log_open {
            tokens.accent_soft
        } else {
            gpui_kit::transparent_black()
        })
        .cursor_pointer()
        .hover(move |s| {
            s.bg(if log_open {
                tokens.accent_soft
            } else {
                tokens.surface_item_hover
            })
        })
        .on_click(|_, _, cx| {
            if let Some(handle) = cx.global::<AppState>().log_window {
                let _ = handle.update(cx, |_, window, _| window.activate_window());
            } else {
                AppState::push_toast(
                    cx,
                    crate::state::ToastKind::Info,
                    t!("nav.logs").to_string(),
                );
            }
        })
        .child(
            Icon::new(IconName::Terminal)
                .size(px(15.0))
                .text_color(if log_open {
                    tokens.accent
                } else {
                    tokens.text_secondary
                }),
        )
        .when(game_running, |el| {
            el.child(
                div()
                    .absolute()
                    .top(px(5.0))
                    .right(px(5.0))
                    .size(px(7.0))
                    .rounded(LayoutTokens::radius_pill())
                    .bg(tokens.status_success),
            )
        })
}

fn render_account_pill(cx: &App, menu_open: bool, account_name: SharedString) -> impl IntoElement {
    let tokens = SilexTheme::tokens(cx);

    div()
        .id("header-account-pill")
        .h(px(32.0))
        .pl(px(6.0))
        .pr(px(8.0))
        .flex()
        .flex_row()
        .items_center()
        .gap(px(6.0))
        .rounded(LayoutTokens::radius_pill())
        .border_1()
        .border_color(if menu_open {
            tokens.accent
        } else {
            tokens.border_subtle
        })
        .bg(if menu_open {
            tokens.accent_soft
        } else {
            tokens.surface_item
        })
        .cursor_pointer()
        .hover(move |s| {
            s.bg(if menu_open {
                tokens.accent_soft
            } else {
                tokens.surface_item_hover
            })
            .border_color(if menu_open {
                tokens.accent
            } else {
                tokens.border_strong
            })
        })
        .on_click(|_, _, cx| {
            let accounts = cx.global::<AppState>().accounts.clone();
            accounts.update(cx, |state, cx| state.toggle_menu(cx));
        })
        .child(
            div()
                .size(px(20.0))
                .rounded(px(5.0))
                .bg(tokens.accent_soft)
                .flex()
                .items_center()
                .justify_center()
                .child(
                    Icon::new(IconName::User)
                        .size(px(12.0))
                        .text_color(tokens.accent),
                ),
        )
        .child(
            div()
                .max_w(px(96.0))
                .overflow_hidden()
                .text_size(px(12.5))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(if menu_open {
                    tokens.text_strong
                } else {
                    tokens.text_primary
                })
                .child(account_name),
        )
        .child(
            Icon::new(IconName::ChevronDown)
                .size(px(12.0))
                .text_color(if menu_open {
                    tokens.accent
                } else {
                    tokens.text_muted
                }),
        )
}

fn render_window_controls(cx: &App) -> impl IntoElement {
    let tokens = SilexTheme::tokens(cx);

    div()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(2.0))
        .child(
            div()
                .id("win-minimize")
                .w(px(30.0))
                .h(px(28.0))
                .flex()
                .items_center()
                .justify_center()
                .rounded(LayoutTokens::radius_xs())
                .cursor_pointer()
                .window_control_area(WindowControlArea::Min)
                .hover(move |s| s.bg(tokens.surface_item_hover))
                .on_click(|_, window, cx| {
                    cx.stop_propagation();
                    window.minimize_window();
                })
                .child(
                    Icon::new(IconName::Minus)
                        .size(px(13.0))
                        .text_color(tokens.text_secondary),
                ),
        )
        .child(
            div()
                .id("win-maximize")
                .w(px(30.0))
                .h(px(28.0))
                .flex()
                .items_center()
                .justify_center()
                .rounded(LayoutTokens::radius_xs())
                .cursor_pointer()
                .window_control_area(WindowControlArea::Max)
                .hover(move |s| s.bg(tokens.surface_item_hover))
                .on_click(|_, window, cx| {
                    cx.stop_propagation();
                    window.zoom_window();
                })
                .child(
                    Icon::new(IconName::Square)
                        .size(px(11.0))
                        .text_color(tokens.text_secondary),
                ),
        )
        .child(
            div()
                .id("win-close")
                .w(px(30.0))
                .h(px(28.0))
                .flex()
                .items_center()
                .justify_center()
                .rounded(LayoutTokens::radius_xs())
                .cursor_pointer()
                .window_control_area(WindowControlArea::Close)
                .hover(move |s| s.bg(tokens.status_danger_solid))
                .on_click(|_, _, cx| {
                    cx.stop_propagation();
                    cx.quit();
                })
                .child(
                    Icon::new(IconName::X)
                        .size(px(13.0))
                        .text_color(tokens.text_secondary),
                ),
        )
}

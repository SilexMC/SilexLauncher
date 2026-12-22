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

use crate::components::{PillNavItem, PixelAvatar, TopNavTrack};
use crate::state::{AppState, LaunchPhase, NavRoute};
use crate::theme::{LayoutTokens, SilexTheme};

fn drag_spacer() -> gpui_kit::Div {
    div()
        .flex_1()
        .h_full()
        .window_control_area(WindowControlArea::Drag)
}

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
    let account_seed: Option<SharedString> = account_state
        .active_account()
        .map(|a| a.username.clone().into());
    let account_name: SharedString = account_seed
        .clone()
        .unwrap_or_else(|| t!("accounts.guest").to_string().into());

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
        .gap(px(12.0))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .h_full()
                .flex()
                .flex_row()
                .items_center()
                .child(render_brand_area(cx))
                .child(drag_spacer()),
        )
        .child(render_center_nav(active_route))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .h_full()
                .flex()
                .flex_row()
                .items_center()
                .justify_end()
                .child(drag_spacer())
                .child(render_right_controls(
                    cx,
                    log_open,
                    game_running,
                    account_menu_open,
                    account_seed,
                    account_name,
                )),
        )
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
            let versions = cx.global::<AppState>().versions.clone();
            versions.update(cx, |state, cx| state.close_detail(cx));
            AppState::set_route(cx, NavRoute::Home);
        })
        .child(
            gpui_kit::svg()
                .path(crate::assets::SILEX_LOGO_PATH)
                .size(px(20.0))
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
                    if route != NavRoute::Versions {
                        let versions = cx.global::<AppState>().versions.clone();
                        versions.update(cx, |state, cx| state.close_detail(cx));
                    }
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
    account_seed: Option<SharedString>,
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
        .child(render_account_pill(
            cx,
            account_menu_open,
            account_seed,
            account_name,
        ))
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
    let (border, bg, hover_bg, fg) = if log_open {
        (
            tokens.accent,
            tokens.accent_soft,
            tokens.accent_soft,
            tokens.accent,
        )
    } else {
        (
            gpui_kit::transparent_black(),
            gpui_kit::transparent_black(),
            tokens.surface_item_hover,
            tokens.text_secondary,
        )
    };

    div()
        .id("header-log-btn")
        .relative()
        .size(px(32.0))
        .flex()
        .items_center()
        .justify_center()
        .rounded(LayoutTokens::radius_sm())
        .border_1()
        .border_color(border)
        .bg(bg)
        .cursor_pointer()
        .hover(move |s| s.bg(hover_bg))
        .on_click(|_, _, cx| crate::pages::logs::open_or_focus_log_window(cx))
        .child(Icon::new(IconName::Terminal).size(px(16.0)).text_color(fg))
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

fn render_account_pill(
    cx: &App,
    menu_open: bool,
    account_seed: Option<SharedString>,
    account_name: SharedString,
) -> impl IntoElement {
    let tokens = SilexTheme::tokens(cx);
    let (border, bg, hover_bg, hover_border, name_fg, chevron_fg, chevron_icon) = if menu_open {
        (
            tokens.accent,
            tokens.accent_soft,
            tokens.accent_soft,
            tokens.accent,
            tokens.text_strong,
            tokens.accent,
            IconName::ChevronUp,
        )
    } else {
        (
            tokens.border_subtle,
            tokens.surface_item,
            tokens.surface_item_hover,
            tokens.border_strong,
            tokens.text_primary,
            tokens.text_muted,
            IconName::ChevronDown,
        )
    };
    let avatar = match account_seed {
        Some(seed) => PixelAvatar::new(seed, 20.0)
            .rounded(px(5.0))
            .into_any_element(),
        None => div()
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
            )
            .into_any_element(),
    };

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
        .border_color(border)
        .bg(bg)
        .cursor_pointer()
        .hover(move |s| s.bg(hover_bg).border_color(hover_border))
        .on_click(|_, _, cx| {
            let accounts = cx.global::<AppState>().accounts.clone();
            accounts.update(cx, |state, cx| state.toggle_menu(cx));
        })
        .child(avatar)
        .child(
            div()
                .max_w(px(96.0))
                .overflow_hidden()
                .truncate()
                .text_size(px(12.5))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(name_fg)
                .child(account_name),
        )
        .child(
            Icon::new(chevron_icon)
                .size(px(12.0))
                .text_color(chevron_fg),
        )
}

fn render_window_controls(cx: &App) -> impl IntoElement {
    let tokens = SilexTheme::tokens(cx);
    div()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(2.0))
        .child(render_win_btn(
            "win-minimize",
            IconName::Minus,
            13.0,
            false,
            tokens,
            |window, _| window.minimize_window(),
        ))
        .child(render_win_btn(
            "win-maximize",
            IconName::Square,
            11.0,
            false,
            tokens,
            |window, _| window.zoom_window(),
        ))
        .child(render_win_btn(
            "win-close",
            IconName::X,
            13.0,
            true,
            tokens,
            |_, cx| cx.quit(),
        ))
}

fn render_win_btn(
    id: &'static str,
    icon: IconName,
    icon_px: f32,
    is_close: bool,
    tokens: crate::theme::ThemeTokens,
    on_click: impl Fn(&mut gpui_kit::Window, &mut App) + 'static,
) -> impl IntoElement {
    let (hover_bg, hover_fg): (gpui_kit::Hsla, gpui_kit::Hsla) = if is_close {
        (tokens.status_danger_solid, gpui_kit::rgb(0xFFFFFF).into())
    } else {
        (tokens.surface_item_hover, tokens.text_strong)
    };

    div()
        .id(id)
        .group(id)
        .w(px(30.0))
        .h(px(28.0))
        .flex()
        .items_center()
        .justify_center()
        .rounded(LayoutTokens::radius_xs())
        .cursor_pointer()
        .hover(move |s| s.bg(hover_bg))
        .on_click(move |_, window, cx| {
            cx.stop_propagation();
            on_click(window, cx);
        })
        .child(
            gpui_kit::svg()
                .path(icon.path())
                .size(px(icon_px))
                .text_color(tokens.text_secondary)
                .group_hover(id, move |s| s.text_color(hover_fg)),
        )
}

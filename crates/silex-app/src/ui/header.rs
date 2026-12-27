//! 顶部一体化胶囊标题导航栏（高 `56px`）。
//!
//! 1:1 对照冻结原型 `DesignPrototype/src/components/topHeader.ts`：
//! 左侧几何燧石徽标与版本标识 + 视觉居中 4 项纯净二字导航胶囊 +
//! 右侧独立日志窗快捷钮、当前玩家头像胶囊与极简窗口三键。

use std::sync::Arc;

use gpui_kit::assets::IconName;
use gpui_kit::component::Icon;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, FontWeight, InteractiveElement, IntoElement, ObjectFit, ParentElement, RenderImage,
    SharedString, StatefulInteractiveElement, Styled, StyledImage as _, WindowControlArea, div,
    img, px,
};
use rust_i18n::t;

use crate::components::{PillNavItem, PixelAvatar, TopNavTrack};
use crate::state::instances::LaunchPhase;
use crate::state::{AppState, NavRoute};
use crate::theme::{LayoutTokens, SilexTheme};
use crate::ui::window_controls::render_window_controls;

struct AccountPillProps {
    menu_open: bool,
    seed: Option<SharedString>,
    avatar: Option<Arc<RenderImage>>,
    name: SharedString,
}

fn drag_spacer() -> gpui_kit::Div {
    div()
        .flex_1()
        .h_full()
        .window_control_area(WindowControlArea::Drag)
}

/// 渲染 56px 顶部一体化胶囊标题导航栏。
pub(crate) fn render_top_header(window: &gpui_kit::Window, cx: &App) -> impl IntoElement {
    let is_maximized = window.is_maximized() || window.is_fullscreen();
    let tokens = SilexTheme::tokens(cx);
    let app_state = cx.global::<AppState>();
    let active_route = app_state.route;
    let log_open = app_state.log_window.is_some();
    let game_running = matches!(
        app_state.instances.read(cx).launch_phase,
        LaunchPhase::Running
    );
    let account_state = app_state.accounts.read(cx);
    let account_menu_open = account_state.menu_open;
    let active_account = account_state.active_account();
    let account_seed: Option<SharedString> = active_account.map(|a| a.username.clone().into());
    let account_avatar: Option<Arc<RenderImage>> =
        active_account.and_then(|a| account_state.avatar_image(a.record_id));
    let account_name: SharedString = account_seed
        .clone()
        .unwrap_or_else(|| t!("accounts.guest").to_string().into());

    let account_pill = AccountPillProps {
        menu_open: account_menu_open,
        seed: account_seed,
        avatar: account_avatar,
        name: account_name,
    };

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
        // 左右等权 flex_1 容器包住品牌区与右侧控件，保证中间导航胶囊严格几何居中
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
        .child(div().flex_shrink_0().child(render_center_nav(active_route)))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .h_full()
                .flex()
                .flex_row()
                .items_center()
                .child(drag_spacer())
                .child(render_right_controls(
                    cx,
                    log_open,
                    game_running,
                    is_maximized,
                    account_pill,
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
            let versions = cx.global::<AppState>().instances.clone();
            versions.update(cx, |state, cx| state.close_detail(cx));
            AppState::set_route(cx, NavRoute::Home);
        })
        .child(
            gpui_kit::img(crate::assets::SILEX_LOGO_PATH)
                .size(px(32.0))
                .flex_shrink_0(),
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
            NavRoute::Instances,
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
                    if route != NavRoute::Instances {
                        let versions = cx.global::<AppState>().instances.clone();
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
    is_maximized: bool,
    account_pill: AccountPillProps,
) -> impl IntoElement {
    let tokens = SilexTheme::tokens(cx);

    div()
        .flex()
        .flex_row()
        .items_center()
        .justify_end()
        .gap(px(6.0))
        .child(render_log_button(cx, log_open, game_running))
        .child(render_account_pill(cx, account_pill))
        .child(
            div()
                .w(px(1.0))
                .h(px(18.0))
                .mx(px(4.0))
                .bg(tokens.border_subtle),
        )
        .child(render_window_controls(cx, is_maximized))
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

fn render_account_pill(cx: &App, props: AccountPillProps) -> impl IntoElement {
    let AccountPillProps {
        menu_open,
        seed: account_seed,
        avatar: account_avatar,
        name: account_name,
    } = props;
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
    let avatar = match (account_avatar, account_seed) {
        (Some(image), _) => img(image)
            .size(px(18.0))
            .object_fit(ObjectFit::Cover)
            .flex_shrink_0()
            .into_any_element(),
        (None, Some(seed)) => PixelAvatar::new(seed, 18.0)
            .rounded(px(0.0))
            .into_any_element(),
        (None, None) => div()
            .size(px(18.0))
            .bg(tokens.accent_soft)
            .flex()
            .items_center()
            .justify_center()
            .child(
                Icon::new(IconName::User)
                    .size(px(11.0))
                    .text_color(tokens.accent),
            )
            .into_any_element(),
    };

    div()
        .id("header-account-pill")
        .h(px(32.0))
        .min_w(px(124.0))
        .pl(px(12.0))
        .pr(px(12.0))
        .flex()
        .flex_row()
        .items_center()
        .gap(px(9.0))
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
                .flex_1()
                .min_w_0()
                .max_w(px(136.0))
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
                .flex_shrink_0()
                .text_color(chevron_fg),
        )
}

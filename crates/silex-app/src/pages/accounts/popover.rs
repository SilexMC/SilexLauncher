//! 顶栏右上角 `244px` GitHub 风格账号浮层小菜单（主视图与空态）。

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::{ActiveTheme as _, Icon};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, ClipboardItem, FontWeight, InteractiveElement, IntoElement, MouseButton,
    ParentElement, StatefulInteractiveElement, Styled, Window, div, px,
};
use rust_i18n::t;
use silex_core::auth::AccountSummary;

use crate::pages::accounts::switch_view::{
    render_account_avatar, render_kind_badge, render_menu_item, render_switch_view,
};
use crate::state::accounts::{AccountMenuView, AddAccountTab, actions as account_actions};
use crate::state::{AppState, NavRoute, ToastKind};
use crate::ui::theme::{LayoutTokens, SilexTheme};
use crate::ui::widgets::motion::mount_entrance;
use crate::ui::widgets::{InlineHint, Tone};

/// 将标准 36 位 UUID 缩短为 `8f3a...aa22` 紧凑展示形式。
pub(crate) fn format_short_uuid(uuid: &str) -> String {
    if uuid.len() <= 14 {
        return uuid.to_owned();
    }
    let prefix: String = uuid.chars().take(4).collect();
    let suffix: String = uuid
        .chars()
        .rev()
        .take(4)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect();
    format!("{prefix}...{suffix}")
}

/// 渲染顶栏账号浮层小菜单（展开时附带透明点击外部关闭层）。
pub(crate) fn render_account_popover(window: &mut Window, cx: &mut App) -> AnyElement {
    let tokens = SilexTheme::tokens(cx);
    let accounts_state = cx.global::<AppState>().accounts.read(cx);
    if !accounts_state.menu_open {
        return div().into_any_element();
    }
    let view = accounts_state.menu_view;
    let active = accounts_state.active_account().cloned();
    let all_accounts = accounts_state.accounts.clone();
    let keyring_unavailable = accounts_state.keyring_unavailable;
    let (pop_opacity, pop_offset_y) =
        mount_entrance("account-popover-enter", -8.0, 200, window, cx);

    div()
        .id("account-popover-backdrop")
        .absolute()
        .inset_0()
        .occlude()
        .on_mouse_down(MouseButton::Left, |_, _, cx| {
            cx.stop_propagation();
            let accounts = cx.global::<AppState>().accounts.clone();
            accounts.update(cx, |s, cx| s.close_menu(cx));
        })
        .on_click(|_, _, cx| {
            cx.stop_propagation();
            let accounts = cx.global::<AppState>().accounts.clone();
            accounts.update(cx, |s, cx| s.close_menu(cx));
        })
        .child(
            div()
                .id("account-popover-card")
                .absolute()
                .top(px(LayoutTokens::HEADER_H - 4.0) + pop_offset_y)
                .right(px(112.0))
                .w(px(LayoutTokens::ACCOUNT_POPOVER_W))
                .p(px(12.0))
                .opacity(pop_opacity)
                .bg(tokens.surface_modal)
                .border_1()
                .border_color(tokens.border_strong)
                .rounded(LayoutTokens::radius_hero())
                .shadow(tokens.shadow_window())
                .flex()
                .flex_col()
                .gap(px(10.0))
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(|_, _, cx| cx.stop_propagation())
                .child(match (view, active) {
                    (AccountMenuView::Switch, _) => {
                        render_switch_view(cx, &all_accounts).into_any_element()
                    }
                    (AccountMenuView::Main, Some(acc)) => {
                        render_main_view(cx, &acc, keyring_unavailable).into_any_element()
                    }
                    (AccountMenuView::Main, None) => {
                        render_empty_view(cx, keyring_unavailable).into_any_element()
                    }
                }),
        )
        .into_any_element()
}

fn render_empty_view(cx: &App, keyring_unavailable: bool) -> impl IntoElement {
    let tokens = SilexTheme::tokens(cx);

    div()
        .flex()
        .flex_col()
        .gap(px(10.0))
        .p(px(4.0))
        .child(
            div()
                .text_size(px(13.0))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(tokens.text_strong)
                .child(t!("accounts.guest").to_string()),
        )
        .when(keyring_unavailable, |col| {
            col.child(InlineHint::new(
                Tone::Warning,
                t!("accounts.keyring_unavailable").to_string(),
            ))
        })
        .child(
            Button::new("acct-pop-empty-add")
                .primary()
                .label(t!("accounts.add_account").to_string())
                .on_click(|_, _, cx| {
                    let accounts = cx.global::<AppState>().accounts.clone();
                    accounts.update(cx, |s, cx| s.open_add_modal(AddAccountTab::Microsoft, cx));
                }),
        )
}

fn render_main_view(
    cx: &App,
    active: &AccountSummary,
    keyring_unavailable: bool,
) -> impl IntoElement {
    let tokens = SilexTheme::tokens(cx);
    let remove_id = active.record_id;

    div()
        .flex()
        .flex_col()
        .gap(px(10.0))
        .child(render_main_header(cx, active))
        .child(render_uuid_copy_bar(cx, &active.profile_uuid.to_string()))
        .when(keyring_unavailable, |col| {
            col.child(InlineHint::new(
                Tone::Warning,
                t!("accounts.keyring_unavailable").to_string(),
            ))
        })
        .child(div().h(px(1.0)).mx(px(-12.0)).bg(tokens.border_subtle))
        .child(render_menu_item(
            cx,
            "acct-pop-wardrobe",
            IconName::Palette,
            t!("accounts.wardrobe").to_string(),
            false,
            |cx| {
                let accounts = cx.global::<AppState>().accounts.clone();
                accounts.update(cx, |s, cx| s.close_menu(cx));
                AppState::set_route(cx, NavRoute::Wardrobe);
            },
        ))
        .child(render_menu_item(
            cx,
            "acct-pop-refresh",
            IconName::RefreshCw,
            t!("accounts.refresh").to_string(),
            false,
            account_actions::refresh_active_account,
        ))
        .child(div().h(px(1.0)).mx(px(-12.0)).bg(tokens.border_subtle))
        .child(render_menu_item(
            cx,
            "acct-pop-remove",
            IconName::Trash,
            t!("accounts.remove").to_string(),
            true,
            move |cx| account_actions::remove_account(cx, remove_id),
        ))
}

fn render_main_header(cx: &App, active: &AccountSummary) -> impl IntoElement {
    let tokens = SilexTheme::tokens(cx);
    div()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(10.0))
        .px(px(2.0))
        .child(render_account_avatar(cx, active, 40.0, 0.0))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(3.0))
                .child(
                    div()
                        .text_size(px(13.5))
                        .font_weight(FontWeight::BOLD)
                        .text_color(tokens.text_strong)
                        .overflow_hidden()
                        .child(active.username.clone()),
                )
                .child(render_kind_badge(&active.kind)),
        )
        .child(
            div()
                .id("acct-pop-switch-btn")
                .size(px(28.0))
                .flex_shrink_0()
                .rounded(LayoutTokens::radius_xs())
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .hover(move |s| s.bg(tokens.surface_item_hover))
                .on_click(|_, _, cx| {
                    let accounts = cx.global::<AppState>().accounts.clone();
                    accounts.update(cx, |s, cx| {
                        s.set_menu_view(AccountMenuView::Switch, cx);
                    });
                })
                .child(
                    Icon::new(IconName::ArrowLeftRight)
                        .size(px(14.0))
                        .text_color(tokens.text_secondary),
                ),
        )
}

fn render_uuid_copy_bar(cx: &App, uuid_full: &str) -> impl IntoElement {
    let tokens = SilexTheme::tokens(cx);
    let uuid_short = format_short_uuid(uuid_full);
    let uuid_copy = uuid_full.to_owned();

    div()
        .id("acct-pop-uuid-bar")
        .w_full()
        .px(px(10.0))
        .py(px(7.0))
        .rounded(LayoutTokens::radius_sm())
        .bg(tokens.surface_item)
        .border_1()
        .border_color(tokens.border_subtle)
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .cursor_pointer()
        .hover(move |s| {
            s.bg(tokens.surface_item_hover)
                .border_color(tokens.border_strong)
        })
        .on_click(move |_, _, cx| {
            cx.write_to_clipboard(ClipboardItem::new_string(uuid_copy.clone()));
            AppState::push_toast(
                cx,
                ToastKind::Success,
                t!("accounts.uuid_copied").to_string(),
            );
        })
        .child(
            div()
                .font_family(cx.theme().mono_font_family.clone())
                .text_size(px(11.5))
                .text_color(tokens.text_secondary)
                .child(format!("UUID: {uuid_short}")),
        )
        .child(
            Icon::new(IconName::Copy)
                .size(px(12.0))
                .text_color(tokens.text_muted),
        )
}

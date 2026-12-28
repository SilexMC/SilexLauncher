//! 顶栏账号浮层 `⇄` 原地切号子视图与共享渲染辅助。

use gpui_kit::assets::IconName;
use gpui_kit::component::Icon;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, FontWeight, InteractiveElement, IntoElement, ObjectFit, ParentElement,
    StatefulInteractiveElement, Styled, StyledImage as _, div, img, px,
};
use rust_i18n::t;
use silex_core::auth::{AccountKind, AccountSummary};

use crate::state::AppState;
use crate::state::accounts::{AccountMenuView, AddAccountTab, actions as account_actions};
use crate::ui::theme::{LayoutTokens, SilexTheme};
use crate::ui::widgets::{PixelAvatar, StatusBadge, Tone};

/// 渲染 `⇄` 原地切号子视图（返回按钮 + 账号切换列表 + 添加账号入口）。
pub(crate) fn render_switch_view(cx: &App, accounts: &[AccountSummary]) -> impl IntoElement {
    let tokens = SilexTheme::tokens(cx);
    let active_id = cx
        .global::<AppState>()
        .accounts
        .read(cx)
        .active_account()
        .map(|a| a.record_id);

    div()
        .flex()
        .flex_col()
        .gap(px(10.0))
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .gap(px(6.0))
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(6.0))
                        .child(
                            div()
                                .id("acct-switch-back")
                                .size(px(26.0))
                                .rounded(LayoutTokens::radius_xs())
                                .flex()
                                .items_center()
                                .justify_center()
                                .cursor_pointer()
                                .hover(move |s| s.bg(tokens.surface_item_hover))
                                .on_click(|_, _, cx| {
                                    let acct = cx.global::<AppState>().accounts.clone();
                                    acct.update(cx, |s, cx| {
                                        s.set_menu_view(AccountMenuView::Main, cx);
                                    });
                                })
                                .child(
                                    Icon::new(IconName::ArrowLeft)
                                        .size(px(14.0))
                                        .text_color(tokens.text_secondary),
                                ),
                        )
                        .child(
                            div()
                                .text_size(px(13.0))
                                .font_weight(FontWeight::BOLD)
                                .text_color(tokens.text_strong)
                                .child(t!("accounts.switch_account").to_string()),
                        ),
                )
                .child(StatusBadge::new(accounts.len().to_string()).tone(Tone::Neutral)),
        )
        .child(
            div()
                .id("acct-switch-list")
                .flex()
                .flex_col()
                .gap(px(4.0))
                .max_h(px(220.0))
                .overflow_y_scroll()
                .children(accounts.iter().enumerate().map(|(idx, acc)| {
                    render_switch_account_row(cx, idx, acc, active_id == Some(acc.record_id))
                })),
        )
        .child(div().h(px(1.0)).mx(px(-12.0)).bg(tokens.border_subtle))
        .child(render_menu_item(
            cx,
            "acct-switch-add",
            IconName::Plus,
            t!("accounts.add_account").to_string(),
            false,
            |cx| {
                let acct = cx.global::<AppState>().accounts.clone();
                acct.update(cx, |s, cx| s.open_add_modal(AddAccountTab::Microsoft, cx));
            },
        ))
}

fn render_switch_account_row(
    cx: &App,
    idx: usize,
    acc: &AccountSummary,
    is_active: bool,
) -> impl IntoElement {
    let tokens = SilexTheme::tokens(cx);
    let target_id = acc.record_id;

    div()
        .id(("acct-switch-row", idx))
        .w_full()
        .px(px(8.0))
        .py(px(7.0))
        .rounded(LayoutTokens::radius_sm())
        .bg(if is_active {
            tokens.accent_soft
        } else {
            gpui_kit::transparent_black()
        })
        .flex()
        .flex_row()
        .items_center()
        .gap(px(8.0))
        .cursor_pointer()
        .hover(move |s| {
            s.bg(if is_active {
                tokens.accent_soft
            } else {
                tokens.surface_item_hover
            })
        })
        .on_click(move |_, _, cx| {
            if !is_active {
                account_actions::select_active_account(cx, target_id);
            } else {
                let acct = cx.global::<AppState>().accounts.clone();
                acct.update(cx, |s, cx| {
                    s.set_menu_view(AccountMenuView::Main, cx);
                });
            }
        })
        .child(render_account_avatar(cx, acc, 30.0, 0.0))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(2.0))
                .child(
                    div()
                        .text_size(px(12.5))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(tokens.text_strong)
                        .overflow_hidden()
                        .child(acc.username.clone()),
                )
                .child(render_kind_badge(&acc.kind)),
        )
        .when(is_active, |row| {
            row.child(
                Icon::new(IconName::Check)
                    .size(px(14.0))
                    .text_color(tokens.accent),
            )
        })
}

/// 渲染方形圆角玩家头像（优先使用真实皮肤头部纹理，未就绪时回落至像素占位头像）。
pub(crate) fn render_account_avatar(
    cx: &App,
    acc: &AccountSummary,
    size: f32,
    radius: f32,
) -> AnyElement {
    if let Some(image) = cx
        .global::<AppState>()
        .accounts
        .read(cx)
        .avatar_image(acc.record_id)
    {
        return img(image)
            .id(("acct-skin-avatar", acc.record_id.as_u128() as usize))
            .size(px(size))
            .rounded(px(radius))
            .object_fit(ObjectFit::Cover)
            .flex_shrink_0()
            .into_any_element();
    }
    PixelAvatar::new(acc.username.clone(), size)
        .rounded(px(radius))
        .into_any_element()
}

/// 渲染账号身份副标题徽章（微软正版 / 外置皮肤站域名 / 离线模式）。
pub(crate) fn render_kind_badge(kind: &AccountKind) -> impl IntoElement {
    let (label, tone) = match kind {
        AccountKind::Microsoft => (t!("accounts.type_microsoft").to_string(), Tone::Success),
        AccountKind::Yggdrasil { api_root, .. } => {
            let host = api_root
                .trim_start_matches("https://")
                .trim_start_matches("http://")
                .split('/')
                .next()
                .filter(|s| !s.is_empty())
                .map(ToOwned::to_owned)
                .unwrap_or_else(|| t!("accounts.type_yggdrasil").to_string());
            (host, Tone::Info)
        }
        AccountKind::Offline => (t!("accounts.type_offline").to_string(), Tone::Neutral),
    };
    StatusBadge::new(label).tone(tone).with_dot()
}

/// 渲染账号浮层内的单行操作项。
pub(crate) fn render_menu_item(
    cx: &App,
    id: &'static str,
    icon: IconName,
    label: String,
    danger: bool,
    on_click: impl Fn(&mut App) + 'static,
) -> impl IntoElement {
    let tokens = SilexTheme::tokens(cx);
    let fg = if danger {
        tokens.status_danger
    } else {
        tokens.text_primary
    };
    let hover_bg = if danger {
        tokens.status_danger_bg
    } else {
        tokens.surface_item_hover
    };

    div()
        .id(id)
        .w_full()
        .px(px(8.0))
        .py(px(7.0))
        .rounded(LayoutTokens::radius_sm())
        .flex()
        .flex_row()
        .items_center()
        .gap(px(8.0))
        .text_size(px(12.5))
        .font_weight(FontWeight::MEDIUM)
        .text_color(fg)
        .cursor_pointer()
        .hover(move |s| s.bg(hover_bg))
        .on_click(move |_, _, cx| on_click(cx))
        .child(Icon::new(icon).size(px(14.0)).text_color(fg))
        .child(label)
}

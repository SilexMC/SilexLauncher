//! 添加账号弹窗：微软账号（Device Code 与 PKCE）登录标签页。

use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    ClipboardItem, Context, FontWeight, IntoElement, ParentElement, SharedString, Styled, div, px,
};
use rust_i18n::t;

use super::AddAccountModal;
use crate::app::{AppState, ToastKind};
use crate::features::accounts::{
    AccountStoreGlobal, DeviceCodeState, actions as account_actions, login_flows,
};
use crate::ui::theme::{LayoutTokens, SilexTheme, ThemeTokens};

impl AddAccountModal {
    pub(super) fn render_microsoft_tab(
        &self,
        busy: bool,
        device_code: Option<&DeviceCodeState>,
        pkce_url: Option<&str>,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let tokens = SilexTheme::tokens(cx);
        let mono_font = cx.theme().mono_font_family.clone();

        div()
            .flex()
            .flex_col()
            .gap(px(12.0))
            .when_some(device_code, |col, dc| {
                col.child(render_device_code_card(dc, tokens, mono_font))
            })
            .when_some(pkce_url, |col, url| {
                col.child(render_pkce_waiting_card(url, tokens))
            })
            .when(!busy, |col| {
                col.child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(12.0))
                        .pt(px(4.0))
                        .child(
                            div().flex_1().min_w_0().child(
                                Button::new("acct-ms-start-device")
                                    .primary()
                                    .w_full()
                                    .h(px(46.0))
                                    .text_size(px(14.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .label(t!("accounts.ms_device_code").to_string())
                                    .on_click(|_, _, cx| {
                                        login_flows::start_microsoft_device_code(cx);
                                    }),
                            ),
                        )
                        .child(
                            div().flex_1().min_w_0().child(
                                Button::new("acct-ms-start-pkce")
                                    .w_full()
                                    .h(px(46.0))
                                    .text_size(px(14.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .label(t!("accounts.ms_pkce").to_string())
                                    .on_click(|_, _, cx| {
                                        login_flows::start_microsoft_pkce(cx);
                                    }),
                            ),
                        ),
                )
            })
    }
}

fn render_device_code_card(
    dc: &DeviceCodeState,
    tokens: ThemeTokens,
    mono_font: SharedString,
) -> impl IntoElement {
    div()
        .p(px(12.0))
        .rounded(LayoutTokens::radius_sm())
        .bg(tokens.surface_item)
        .border_1()
        .border_color(tokens.accent)
        .flex()
        .flex_col()
        .gap(px(8.0))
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
                        .flex_col()
                        .gap(px(2.0))
                        .child(
                            div()
                                .font_family(mono_font)
                                .text_size(px(18.0))
                                .font_weight(FontWeight::BOLD)
                                .text_color(tokens.text_strong)
                                .child(dc.user_code.clone()),
                        )
                        .child(
                            div()
                                .text_size(px(11.5))
                                .text_color(tokens.text_secondary)
                                .child(dc.verification_uri.clone()),
                        ),
                )
                .child(
                    Button::new("acct-ms-copy-open")
                        .primary()
                        .label(t!("accounts.ms_copy_open").to_string())
                        .on_click(|_, _, cx| {
                            let info = AccountStoreGlobal::entity(cx)
                                .read(cx)
                                .auth_flow
                                .device_code()
                                .map(|d| (d.user_code.clone(), d.verification_uri.clone()));
                            if let Some((code, uri)) = info {
                                cx.write_to_clipboard(ClipboardItem::new_string(code));
                                account_actions::open_url(cx, &uri);
                                AppState::push_toast(
                                    cx,
                                    ToastKind::Success,
                                    t!("common.copied").to_string(),
                                );
                            }
                        }),
                ),
        )
        .child(
            div()
                .text_size(px(11.5))
                .text_color(tokens.accent)
                .child(dc.step_label.clone()),
        )
}

fn render_pkce_waiting_card(_url: &str, tokens: ThemeTokens) -> impl IntoElement {
    div()
        .p(px(12.0))
        .rounded(LayoutTokens::radius_sm())
        .bg(tokens.surface_item)
        .border_1()
        .border_color(tokens.border_strong)
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .gap(px(10.0))
        .child(
            div()
                .text_size(px(12.5))
                .text_color(tokens.text_primary)
                .child(t!("accounts.ms_pkce_waiting").to_string()),
        )
        .child(
            Button::new("acct-ms-reopen-pkce")
                .label(t!("accounts.ms_open_browser").to_string())
                .on_click(|_, _, cx| {
                    let url = AccountStoreGlobal::entity(cx)
                        .read(cx)
                        .auth_flow
                        .pkce_authorize_url()
                        .map(str::to_owned);
                    if let Some(url) = url {
                        account_actions::open_url(cx, &url);
                    }
                }),
        )
}

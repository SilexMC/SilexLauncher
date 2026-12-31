//! 添加账号模态弹窗视图（微软 Device Code & PKCE / Yggdrasil ALI 多角色 / 离线模式）。
//!
//! 严格使用 `gpui_kit::component::input::{Input, InputState}` 保障 Windows 中文 IME 上屏。

mod microsoft;
mod yggdrasil;

use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, AppContext, Context, Entity, Focusable, IntoElement, ParentElement, Render, Styled,
    Subscription, Window, div, px,
};
use rust_i18n::t;

use super::{
    AccountStoreGlobal, AccountStoreState, AddAccountTab, actions as account_actions, login_flows,
};
use crate::app::AppState;
use crate::infra::i18n::AppLocale;
use crate::ui::theme::{LayoutTokens, SilexTheme, ThemeTokens};
use crate::ui::top_nav::{SubTabBar, SubTabItem};
use crate::ui::widgets::{InlineHint, ModalDialog, Tone};

/// 持有原生输入状态的添加账号模态弹窗实体。
pub(crate) struct AddAccountModal {
    pub(super) offline_name: Entity<InputState>,
    pub(super) ygg_server: Entity<InputState>,
    pub(super) ygg_user: Entity<InputState>,
    pub(super) ygg_pass: Entity<InputState>,
    pub(super) ygg_pass_masked: bool,
    last_locale: AppLocale,
    _subscriptions: Vec<Subscription>,
}

impl AddAccountModal {
    /// 创建弹窗实体并初始化全部原生 `InputState`。
    pub(crate) fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let offline_name = cx.new(|cx| {
            InputState::new(window, cx).placeholder(t!("accounts.offline_placeholder").to_string())
        });
        let ygg_server = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(t!("accounts.yggdrasil_server").to_string())
                .default_value("https://littleskin.cn/api/yggdrasil")
        });
        let ygg_user = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(t!("accounts.yggdrasil_user_placeholder").to_string())
        });
        let ygg_pass = cx.new(|cx| InputState::new(window, cx).masked(true));

        let accounts = AccountStoreGlobal::entity(cx);
        let mut subscriptions = vec![cx.observe(&accounts, |_, _, cx| cx.notify())];
        for input in [&offline_name, &ygg_server, &ygg_user, &ygg_pass] {
            subscriptions.push(cx.subscribe(input, |_, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Focus | InputEvent::Blur) {
                    cx.notify();
                }
            }));
        }

        Self {
            offline_name,
            ygg_server,
            ygg_user,
            ygg_pass,
            ygg_pass_masked: true,
            last_locale: cx.global::<AppState>().locale,
            _subscriptions: subscriptions,
        }
    }

    fn build_submit_button(
        &self,
        tab: AddAccountTab,
        busy: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        Button::new("acct-modal-submit")
            .primary()
            .label(if busy {
                t!("common.loading").to_string()
            } else {
                t!("common.confirm").to_string()
            })
            .on_click(cx.listener(move |this, _, _, cx| {
                if busy {
                    return;
                }
                match tab {
                    AddAccountTab::Offline => {
                        let name = this.offline_name.read(cx).value().to_string();
                        account_actions::add_offline_account(cx, &name);
                    }
                    AddAccountTab::Yggdrasil => {
                        let srv = this.ygg_server.read(cx).value().to_string();
                        let usr = this.ygg_user.read(cx).value().to_string();
                        let pwd = this.ygg_pass.read(cx).value().to_string();
                        login_flows::start_yggdrasil_login(cx, srv, usr, pwd);
                    }
                    AddAccountTab::Microsoft => {}
                }
            }))
    }

    fn render_offline_tab(&self, window: &Window, cx: &App) -> impl IntoElement {
        let tokens = SilexTheme::tokens(cx);
        div()
            .flex()
            .flex_col()
            .gap(px(10.0))
            .pt(px(6.0))
            .child(recessed_input(&self.offline_name, None, tokens, window, cx))
    }
}

impl Render for AddAccountModal {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let locale = cx.global::<AppState>().locale;
        if self.last_locale != locale {
            self.last_locale = locale;
            for (input, text) in [
                (
                    &self.offline_name,
                    t!("accounts.offline_placeholder").to_string(),
                ),
                (
                    &self.ygg_server,
                    t!("accounts.yggdrasil_server").to_string(),
                ),
                (
                    &self.ygg_user,
                    t!("accounts.yggdrasil_user_placeholder").to_string(),
                ),
            ] {
                input.update(cx, |s, cx| s.set_placeholder(text, window, cx));
            }
        }
        let acct_entity = AccountStoreGlobal::entity(cx);
        let (tab, busy, last_error, keyring_unavail, has_pending_ygg) = {
            let acct_state = acct_entity.read(cx);
            if !acct_state.add_modal_open {
                return div().into_any_element();
            }
            (
                acct_state.add_tab,
                acct_state.is_busy(),
                acct_state.last_error.clone(),
                acct_state.is_keyring_unavailable(),
                acct_state.auth_flow.pending_yggdrasil().is_some(),
            )
        };

        let body = match tab {
            AddAccountTab::Microsoft => {
                let acct_state = acct_entity.read(cx);
                self.render_microsoft_tab(
                    busy,
                    acct_state.auth_flow.device_code(),
                    acct_state.auth_flow.pkce_authorize_url(),
                    cx,
                )
                .into_any_element()
            }
            AddAccountTab::Yggdrasil => self.render_yggdrasil_tab(window, cx).into_any_element(),
            AddAccountTab::Offline => self.render_offline_tab(window, cx).into_any_element(),
        };

        let mut dialog =
            ModalDialog::new("add-account-modal", t!("accounts.add_account").to_string())
                .width(452.0)
                .on_close(|_, _, cx| {
                    let a = AccountStoreGlobal::entity(cx);
                    a.update(cx, AccountStoreState::close_add_modal);
                })
                .child(render_account_tabs(tab))
                .child(body);

        if let Some(err) = last_error {
            dialog = dialog.child(InlineHint::new(Tone::Danger, err));
            if keyring_unavail {
                dialog = dialog.child(
                    Button::new("acct-enable-memory-session")
                        .label(t!("accounts.use_memory_session").to_string())
                        .on_click(|_, _, cx| account_actions::enable_in_memory_session(cx)),
                );
            }
        }

        if tab != AddAccountTab::Microsoft && !has_pending_ygg {
            dialog = dialog.footer_action(self.build_submit_button(tab, busy, cx));
        }

        dialog.into_any_element()
    }
}

fn render_account_tabs(tab: AddAccountTab) -> SubTabBar {
    SubTabBar::new(vec![
        SubTabItem::new("add-tab-ms", t!("accounts.type_microsoft").to_string())
            .active(tab == AddAccountTab::Microsoft)
            .on_click(|_, _, cx| {
                let a = AccountStoreGlobal::entity(cx);
                a.update(cx, |s, cx| s.set_add_tab(AddAccountTab::Microsoft, cx));
            }),
        SubTabItem::new("add-tab-ygg", t!("accounts.type_yggdrasil").to_string())
            .active(tab == AddAccountTab::Yggdrasil)
            .on_click(|_, _, cx| {
                let a = AccountStoreGlobal::entity(cx);
                a.update(cx, |s, cx| s.set_add_tab(AddAccountTab::Yggdrasil, cx));
            }),
        SubTabItem::new("add-tab-off", t!("accounts.type_offline").to_string())
            .active(tab == AddAccountTab::Offline)
            .on_click(|_, _, cx| {
                let a = AccountStoreGlobal::entity(cx);
                a.update(cx, |s, cx| s.set_add_tab(AddAccountTab::Offline, cx));
            }),
    ])
    .pill_track()
    .equal_width(true)
}

pub(super) fn recessed_input(
    state: &Entity<InputState>,
    trailing: Option<gpui_kit::AnyElement>,
    tokens: ThemeTokens,
    window: &Window,
    cx: &App,
) -> impl IntoElement {
    let focused = state.read(cx).focus_handle(cx).is_focused(window);
    let input = Input::new(state).appearance(false);

    div()
        .w_full()
        .h(px(38.0))
        .pl(px(12.0))
        .pr(if trailing.is_some() {
            px(6.0)
        } else {
            px(12.0)
        })
        .flex()
        .flex_row()
        .items_center()
        .gap(px(6.0))
        .rounded(LayoutTokens::radius_sm())
        .bg(tokens.bg_canvas)
        .border_1()
        .border_color(if focused {
            tokens.accent
        } else {
            tokens.border_subtle
        })
        .child(div().flex_1().min_w_0().child(input.w_full()))
        .when_some(trailing, ParentElement::child)
}

//! 添加账号模态弹窗视图（微软 Device Code & PKCE / Yggdrasil ALI 多角色 / 离线模式）。
//!
//! 严格使用 `gpui_kit::component::input::{Input, InputState}` 保障 Windows 中文 IME 上屏。

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::{ActiveTheme as _, Icon};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AppContext, ClipboardItem, Context, Entity, FontWeight, InteractiveElement, IntoElement,
    ParentElement, Render, SharedString, StatefulInteractiveElement, Styled, Subscription, Window,
    div, px,
};
use rust_i18n::t;

use crate::components::{InlineHint, ModalDialog, SubTabBar, SubTabItem, Tone};
use crate::state::accounts::{actions as account_actions, login_flows};
use crate::state::{AddAccountTab, AppState, DeviceCodeState, ToastKind};
use crate::theme::{LayoutTokens, SilexTheme};

/// 持有原生输入状态的添加账号模态弹窗实体。
pub(crate) struct AddAccountModal {
    offline_name: Entity<InputState>,
    ygg_server: Entity<InputState>,
    ygg_user: Entity<InputState>,
    ygg_pass: Entity<InputState>,
    _subscription: Subscription,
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
            InputState::new(window, cx).placeholder(t!("accounts.yggdrasil_user").to_string())
        });
        let ygg_pass = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(t!("accounts.yggdrasil_pass").to_string())
                .masked(true)
        });

        let accounts = cx.global::<AppState>().accounts.clone();
        let subscription = cx.observe(&accounts, |_, _, cx| cx.notify());

        Self {
            offline_name,
            ygg_server,
            ygg_user,
            ygg_pass,
            _subscription: subscription,
        }
    }

    fn render_microsoft_tab(
        &self,
        busy: bool,
        device_code: Option<DeviceCodeState>,
        pkce_url: Option<String>,
        cx: &mut Context<Self>,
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

    fn render_yggdrasil_tab(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let tokens = SilexTheme::tokens(cx);
        let pending = cx
            .global::<AppState>()
            .accounts
            .read(cx)
            .pending_yggdrasil
            .clone();

        if let Some(selection) = pending {
            let profiles: Vec<(uuid::Uuid, String)> = selection
                .available_profiles()
                .iter()
                .map(|p| (p.id, p.name.clone()))
                .collect();
            return div()
                .flex()
                .flex_col()
                .gap(px(8.0))
                .child(InlineHint::new(
                    Tone::Info,
                    t!("accounts.yggdrasil_select_profile").to_string(),
                ))
                .children(profiles.into_iter().enumerate().map(|(idx, (id, name))| {
                    div()
                        .id(("ygg-profile-item", idx))
                        .w_full()
                        .px(px(12.0))
                        .py(px(9.0))
                        .rounded(LayoutTokens::radius_sm())
                        .bg(tokens.surface_item)
                        .border_1()
                        .border_color(tokens.border_subtle)
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .cursor_pointer()
                        .hover(move |s| s.bg(tokens.surface_item_hover).border_color(tokens.accent))
                        .on_click(move |_, _, cx| {
                            login_flows::select_yggdrasil_profile(cx, id);
                        })
                        .child(
                            div()
                                .text_size(px(13.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(tokens.text_strong)
                                .child(name),
                        )
                        .child(
                            Icon::new(IconName::ChevronRight)
                                .size(px(14.0))
                                .text_color(tokens.text_muted),
                        )
                }));
        }

        let field = |label: String, input: Input| {
            div()
                .flex()
                .flex_col()
                .gap(px(5.0))
                .child(
                    div()
                        .text_size(px(12.0))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(tokens.text_secondary)
                        .child(label),
                )
                .child(input)
        };

        div()
            .flex()
            .flex_col()
            .gap(px(12.0))
            .pt(px(2.0))
            .child(field(
                t!("accounts.yggdrasil_server").to_string(),
                Input::new(&self.ygg_server),
            ))
            .child(field(
                t!("accounts.yggdrasil_user").to_string(),
                Input::new(&self.ygg_user),
            ))
            .child(field(
                t!("accounts.yggdrasil_pass").to_string(),
                Input::new(&self.ygg_pass).mask_toggle(),
            ))
    }

    fn render_offline_tab(&self) -> impl IntoElement {
        div()
            .flex()
            .flex_col()
            .gap(px(10.0))
            .child(Input::new(&self.offline_name))
    }
}

impl Render for AddAccountModal {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let acct_state = cx.global::<AppState>().accounts.read(cx);
        if !acct_state.add_modal_open {
            return div().into_any_element();
        }
        let tab = acct_state.add_tab;
        let busy = acct_state.busy;
        let last_error = acct_state.last_error.clone();
        let keyring_unavail = acct_state.keyring_unavailable;
        let device_code = acct_state.device_code.clone();
        let pkce_url = acct_state.pkce_authorize_url.clone();
        let has_pending_ygg = acct_state.pending_yggdrasil.is_some();

        let tabs = SubTabBar::new(vec![
            SubTabItem::new("add-tab-ms", t!("accounts.type_microsoft").to_string())
                .active(tab == AddAccountTab::Microsoft)
                .on_click(|_, _, cx| {
                    let a = cx.global::<AppState>().accounts.clone();
                    a.update(cx, |s, cx| s.set_add_tab(AddAccountTab::Microsoft, cx));
                }),
            SubTabItem::new("add-tab-ygg", t!("accounts.type_yggdrasil").to_string())
                .active(tab == AddAccountTab::Yggdrasil)
                .on_click(|_, _, cx| {
                    let a = cx.global::<AppState>().accounts.clone();
                    a.update(cx, |s, cx| s.set_add_tab(AddAccountTab::Yggdrasil, cx));
                }),
            SubTabItem::new("add-tab-off", t!("accounts.type_offline").to_string())
                .active(tab == AddAccountTab::Offline)
                .on_click(|_, _, cx| {
                    let a = cx.global::<AppState>().accounts.clone();
                    a.update(cx, |s, cx| s.set_add_tab(AddAccountTab::Offline, cx));
                }),
        ])
        .pill_track()
        .equal_width(true);

        let offline_input = self.offline_name.clone();
        let ygg_server = self.ygg_server.clone();
        let ygg_user = self.ygg_user.clone();
        let ygg_pass = self.ygg_pass.clone();

        let mut dialog =
            ModalDialog::new("add-account-modal", t!("accounts.add_account").to_string())
                .width(452.0)
                .on_close(|_, _, cx| {
                    let a = cx.global::<AppState>().accounts.clone();
                    a.update(cx, |s, cx| s.close_add_modal(cx));
                })
                .child(tabs)
                .child(match tab {
                    AddAccountTab::Microsoft => self
                        .render_microsoft_tab(busy, device_code, pkce_url, cx)
                        .into_any_element(),
                    AddAccountTab::Yggdrasil => self.render_yggdrasil_tab(cx).into_any_element(),
                    AddAccountTab::Offline => self.render_offline_tab().into_any_element(),
                });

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

        dialog = dialog.footer_action(
            Button::new("acct-modal-cancel")
                .label(t!("common.cancel").to_string())
                .on_click(|_, _, cx| {
                    let a = cx.global::<AppState>().accounts.clone();
                    a.update(cx, |s, cx| s.close_add_modal(cx));
                }),
        );

        if tab != AddAccountTab::Microsoft && !has_pending_ygg {
            dialog = dialog.footer_action(
                Button::new("acct-modal-submit")
                    .primary()
                    .label(if busy {
                        t!("common.loading").to_string()
                    } else {
                        t!("common.confirm").to_string()
                    })
                    .on_click(move |_, _, cx| {
                        if busy {
                            return;
                        }
                        match tab {
                            AddAccountTab::Offline => {
                                let name = offline_input.read(cx).value().to_string();
                                account_actions::add_offline_account(cx, name);
                            }
                            AddAccountTab::Yggdrasil => {
                                let srv = ygg_server.read(cx).value().to_string();
                                let usr = ygg_user.read(cx).value().to_string();
                                let pwd = ygg_pass.read(cx).value().to_string();
                                login_flows::start_yggdrasil_login(cx, srv, usr, pwd);
                            }
                            AddAccountTab::Microsoft => {}
                        }
                    }),
            );
        }

        dialog.into_any_element()
    }
}

fn render_device_code_card(
    dc: DeviceCodeState,
    tokens: crate::theme::ThemeTokens,
    mono_font: SharedString,
) -> impl IntoElement {
    let copy_code = dc.user_code.clone();
    let open_uri = dc.verification_uri.clone();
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
                                .child(dc.user_code),
                        )
                        .child(
                            div()
                                .text_size(px(11.5))
                                .text_color(tokens.text_secondary)
                                .child(dc.verification_uri),
                        ),
                )
                .child(
                    Button::new("acct-ms-copy-open")
                        .primary()
                        .label(t!("accounts.ms_copy_open").to_string())
                        .on_click(move |_, _, cx| {
                            cx.write_to_clipboard(ClipboardItem::new_string(copy_code.clone()));
                            account_actions::open_url(cx, &open_uri);
                            AppState::push_toast(
                                cx,
                                ToastKind::Success,
                                t!("common.copied").to_string(),
                            );
                        }),
                ),
        )
        .child(
            div()
                .text_size(px(11.5))
                .text_color(tokens.accent)
                .child(dc.step_label),
        )
}

fn render_pkce_waiting_card(url: String, tokens: crate::theme::ThemeTokens) -> impl IntoElement {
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
                .on_click(move |_, _, cx| account_actions::open_url(cx, &url)),
        )
}

//! 3D 皮肤衣柜右侧面板顶部的当前账号同步与披风切换操作条视图。

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::{Disableable as _, Icon, Sizable as _};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{Context, FontWeight, IntoElement, ParentElement, Styled, div, px};
use rust_i18n::t;
use silex_core::auth::{AccountKind, AccountSummary};

use super::WardrobePage;
use crate::state::AppState;
use crate::theme::{LayoutTokens, SilexTheme};

/// 读取当前全局活跃账号摘要。
pub(super) fn active_account_summary(cx: &Context<WardrobePage>) -> Option<AccountSummary> {
    let app = cx.try_global::<AppState>()?;
    let accounts = app.accounts.read(cx);
    let active_id = accounts.active_account_id?;
    accounts
        .accounts
        .iter()
        .find(|acc| acc.record_id == active_id)
        .cloned()
}

/// 渲染右侧面板顶部的当前账号同步与一键应用操作条。
pub(super) fn render_account_sync_bar(
    page: &WardrobePage,
    cx: &mut Context<WardrobePage>,
) -> impl IntoElement {
    let tokens = SilexTheme::tokens(cx);
    let active = active_account_summary(cx);
    let syncing = page.syncing_account;
    let uploading = page.uploading_skin;
    let remote_capes = page.remote_capes.clone();
    let active_cape_id = page.active_cape_id.clone();

    let (title, badge, can_remote_sync, is_microsoft) = match active.as_ref() {
        Some(acc) => match &acc.kind {
            AccountKind::Microsoft => (
                acc.username.clone(),
                t!("wardrobe.account_kind_microsoft").to_string(),
                true,
                true,
            ),
            AccountKind::Yggdrasil { .. } => (
                acc.username.clone(),
                t!("wardrobe.account_kind_yggdrasil").to_string(),
                true,
                false,
            ),
            AccountKind::Offline => (
                acc.username.clone(),
                t!("wardrobe.account_kind_offline").to_string(),
                false,
                false,
            ),
        },
        None => (
            t!("wardrobe.no_active_account").to_string(),
            t!("wardrobe.account_kind_offline").to_string(),
            false,
            false,
        ),
    };

    let mut cape_buttons = Vec::new();
    if is_microsoft && !remote_capes.is_empty() {
        let none_selected = active_cape_id.is_none();
        cape_buttons.push(
            Button::new("wardrobe-cape-none")
                .xsmall()
                .when(none_selected, |b| b.primary())
                .when(!none_selected, |b| b.ghost())
                .label(t!("wardrobe.cape_none").to_string())
                .on_click(cx.listener(|this, _, _, cx| {
                    this.select_microsoft_cape(None, None, cx);
                })),
        );
        for (idx, cape) in remote_capes.iter().enumerate() {
            let cape_id = cape.id.clone();
            let cape_url = cape.url.clone();
            let is_active = cape_id.is_some() && cape_id == active_cape_id;
            let label = if cape.alias.trim().is_empty() {
                t!("wardrobe.cape_label").to_string()
            } else {
                cape.alias.clone()
            };
            cape_buttons.push(
                Button::new(("wardrobe-remote-cape", idx))
                    .xsmall()
                    .when(is_active, |b| b.primary())
                    .when(!is_active, |b| b.ghost())
                    .label(label)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.select_microsoft_cape(cape_id.clone(), Some(cape_url.clone()), cx);
                    })),
            );
        }
    }

    div()
        .w_full()
        .p(px(12.0))
        .rounded(LayoutTokens::radius_card())
        .bg(tokens.surface_card)
        .border_1()
        .border_color(tokens.border_subtle)
        .flex()
        .flex_col()
        .gap(px(8.0))
        .child(
            div()
                .w_full()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .gap(px(10.0))
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(8.0))
                        .min_w_0()
                        .child(
                            Icon::new(IconName::User)
                                .size(px(15.0))
                                .text_color(tokens.accent),
                        )
                        .child(
                            div()
                                .text_size(px(13.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(tokens.text_strong)
                                .truncate()
                                .child(title),
                        )
                        .child(
                            div()
                                .px(px(7.0))
                                .py(px(1.5))
                                .rounded(LayoutTokens::radius_pill())
                                .bg(tokens.surface_input)
                                .text_size(px(10.5))
                                .text_color(tokens.text_secondary)
                                .child(badge),
                        ),
                )
                .child(if can_remote_sync {
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(8.0))
                        .child(
                            Button::new("wardrobe-sync-account")
                                .ghost()
                                .xsmall()
                                .icon(IconName::RefreshCw)
                                .disabled(syncing || uploading)
                                .label(if syncing {
                                    t!("wardrobe.syncing_account").to_string()
                                } else {
                                    t!("wardrobe.sync_account").to_string()
                                })
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.sync_active_account(true, cx);
                                })),
                        )
                        .child(
                            Button::new("wardrobe-apply-account")
                                .primary()
                                .xsmall()
                                .icon(IconName::Upload)
                                .disabled(uploading || syncing)
                                .label(if uploading {
                                    t!("wardrobe.applying_skin").to_string()
                                } else {
                                    t!("wardrobe.apply_to_account").to_string()
                                })
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.apply_selected_skin_to_account(cx);
                                })),
                        )
                } else {
                    div()
                        .text_size(px(11.5))
                        .text_color(tokens.text_muted)
                        .child(t!("wardrobe.offline_sync_hint").to_string())
                }),
        )
        .when(!cape_buttons.is_empty(), |col| {
            col.child(
                div()
                    .w_full()
                    .pt(px(6.0))
                    .border_t_1()
                    .border_color(tokens.border_subtle)
                    .flex()
                    .flex_row()
                    .items_center()
                    .flex_wrap()
                    .gap(px(6.0))
                    .child(
                        div()
                            .text_size(px(11.0))
                            .text_color(tokens.text_secondary)
                            .mr(px(4.0))
                            .child(t!("wardrobe.account_capes_label").to_string()),
                    )
                    .children(cape_buttons),
            )
        })
}

//! 添加账号弹窗：Yggdrasil（外置登录 / ALI 多角色）标签页。

use gpui_kit::assets::IconName;
use gpui_kit::component::Icon;
use gpui_kit::{
    Context, FontWeight, InteractiveElement, IntoElement, ParentElement,
    StatefulInteractiveElement, Styled, Window, div, px,
};
use rust_i18n::t;

use super::{AddAccountModal, recessed_input};
use crate::state::AppState;
use crate::state::accounts::login_flows;
use crate::ui::theme::{LayoutTokens, SilexTheme, ThemeTokens};
use crate::ui::widgets::{InlineHint, Tone};

impl AddAccountModal {
    pub(super) fn render_yggdrasil_tab(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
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
            return render_pending_profile_list(profiles, tokens).into_any_element();
        }

        let field = |label: String, input: gpui_kit::AnyElement| {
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

        let masked = self.ygg_pass_masked;
        let eye_icon = if masked {
            IconName::EyeOff
        } else {
            IconName::Eye
        };
        let pass_entity = self.ygg_pass.clone();
        let eye_toggle = div()
            .id("ygg-pass-eye-toggle")
            .size(px(28.0))
            .flex_shrink_0()
            .rounded(LayoutTokens::radius_xs())
            .flex()
            .items_center()
            .justify_center()
            .cursor_pointer()
            .text_color(tokens.text_secondary)
            .hover(move |s| {
                s.bg(tokens.surface_item_hover)
                    .text_color(tokens.text_strong)
            })
            .on_click(cx.listener(move |this, _, window, cx| {
                this.ygg_pass_masked = !this.ygg_pass_masked;
                pass_entity.update(cx, |s, cx| s.set_masked(this.ygg_pass_masked, window, cx));
                cx.notify();
            }))
            .child(Icon::new(eye_icon).size(px(18.0)));

        div()
            .flex()
            .flex_col()
            .gap(px(12.0))
            .pt(px(10.0))
            .child(field(
                t!("accounts.yggdrasil_server_label").to_string(),
                recessed_input(&self.ygg_server, None, tokens, window, cx).into_any_element(),
            ))
            .child(field(
                t!("accounts.yggdrasil_user").to_string(),
                recessed_input(&self.ygg_user, None, tokens, window, cx).into_any_element(),
            ))
            .child(field(
                t!("accounts.yggdrasil_pass").to_string(),
                recessed_input(
                    &self.ygg_pass,
                    Some(eye_toggle.into_any_element()),
                    tokens,
                    window,
                    cx,
                )
                .into_any_element(),
            ))
            .into_any_element()
    }
}

fn render_pending_profile_list(
    profiles: Vec<(uuid::Uuid, String)>,
    tokens: ThemeTokens,
) -> impl IntoElement {
    div()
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
        }))
}

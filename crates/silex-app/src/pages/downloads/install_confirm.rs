//! Minecraft 原版单版本安装确认子视图。

use gpui_kit::assets::IconName;
use gpui_kit::component::Icon;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::{
    Context, FontWeight, InteractiveElement, IntoElement, ParentElement,
    StatefulInteractiveElement, Styled, div, px,
};
use rust_i18n::t;

use crate::components::{InlineHint, SectionCard, Tone};
use crate::pages::downloads::DownloadsPage;
use crate::state::AppState;
use crate::state::downloads::actions as download_actions;
use crate::theme::{LayoutTokens, SilexTheme};

/// 渲染选中原版版本后的安装确认面板。
pub(crate) fn render_install_confirm(
    version_id: &str,
    cx: &mut Context<DownloadsPage>,
) -> impl IntoElement {
    let tokens = SilexTheme::tokens(cx);
    let ver_for_install = version_id.to_owned();

    div()
        .flex_1()
        .min_h_0()
        .w_full()
        .p(px(LayoutTokens::PAGE_PADDING))
        .flex()
        .flex_col()
        .gap(px(16.0))
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(12.0))
                .child(
                    div()
                        .id("dl-install-back")
                        .size(px(34.0))
                        .rounded(LayoutTokens::radius_sm())
                        .bg(tokens.surface_card)
                        .border_1()
                        .border_color(tokens.border_card)
                        .flex()
                        .items_center()
                        .justify_center()
                        .cursor_pointer()
                        .hover(move |s| s.bg(tokens.surface_card_hover))
                        .on_click(|_, _, cx| {
                            let dl = cx.global::<AppState>().downloads.clone();
                            dl.update(cx, |s, cx| s.select_version(None, cx));
                        })
                        .child(
                            Icon::new(IconName::ArrowLeft)
                                .size(px(15.0))
                                .text_color(tokens.text_primary),
                        ),
                )
                .child(
                    div()
                        .text_size(px(18.0))
                        .font_weight(FontWeight::BOLD)
                        .text_color(tokens.text_strong)
                        .child(format!("Minecraft {version_id}")),
                ),
        )
        .child(
            SectionCard::new()
                .title(t!("downloads.cat_minecraft").to_string())
                .subtitle(version_id.to_owned())
                .child(InlineHint::new(
                    Tone::Info,
                    t!("downloads.vanilla_install_hint").to_string(),
                )),
        )
        .child(
            div().flex().flex_row().justify_center().pt(px(8.0)).child(
                Button::new("dl-start-vanilla-install")
                    .primary()
                    .label(t!("downloads.start_download").to_string())
                    .on_click(move |_, _, cx| {
                        download_actions::start_vanilla_install(cx, ver_for_install.clone());
                    }),
            ),
        )
}

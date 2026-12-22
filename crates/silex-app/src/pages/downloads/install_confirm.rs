//! Minecraft 原版单版本安装配置视图（1:1 对齐冻结原型图 6）。

use gpui_kit::assets::IconName;
use gpui_kit::component::Icon;
use gpui_kit::component::input::Input;
use gpui_kit::{
    Context, FontWeight, InteractiveElement, IntoElement, ParentElement,
    StatefulInteractiveElement, Styled, div, px,
};
use rust_i18n::t;

use crate::components::{PixelBlock, PixelBlockKind};
use crate::pages::downloads::DownloadsPage;
use crate::state::AppState;
use crate::state::downloads::actions as download_actions;
use crate::theme::{LayoutTokens, SilexTheme, ThemeTokens};

const LOADER_ROWS: &[(&str, &str)] = &[
    ("dl-loader-forge", "Forge"),
    ("dl-loader-neoforge", "NeoForge"),
    ("dl-loader-fabric", "Fabric"),
    ("dl-loader-labymod", "LabyMod"),
    ("dl-loader-optifine", "OptiFine"),
];

/// 渲染选中原版版本后的安装配置面板（顶部实例名输入卡 + 5 行加载器卡 + 居中胶囊开始下载钮）。
pub(crate) fn render_install_confirm(
    page: &DownloadsPage,
    version_id: &str,
    cx: &mut Context<DownloadsPage>,
) -> impl IntoElement {
    let tokens = SilexTheme::tokens(cx);
    let ver_for_install = version_id.to_owned();
    let v02_hint = t!("downloads.loader_v02").to_string();

    div()
        .id("dl-install-scroll")
        .flex_1()
        .min_h_0()
        .w_full()
        .overflow_y_scroll()
        .p(px(LayoutTokens::PAGE_PADDING))
        .flex()
        .flex_col()
        .gap(px(12.0))
        .child(render_top_name_card(page, tokens))
        .children(
            LOADER_ROWS
                .iter()
                .map(|(id, name)| render_loader_row(id, name, &v02_hint, tokens)),
        )
        .child(
            div().flex().flex_row().justify_center().pt(px(16.0)).child(
                div()
                    .id("dl-start-vanilla-install")
                    .h(px(44.0))
                    .px(px(32.0))
                    .rounded_full()
                    .bg(tokens.accent)
                    .shadow(tokens.shadow_button_glow())
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(8.0))
                    .text_size(px(14.5))
                    .font_weight(FontWeight::BOLD)
                    .text_color(tokens.accent_fg)
                    .cursor_pointer()
                    .hover(move |s| s.bg(tokens.accent_hover))
                    .on_click(move |_, _, cx| {
                        download_actions::start_vanilla_install(cx, ver_for_install.clone());
                    })
                    .child(
                        Icon::new(IconName::Download)
                            .size(px(16.0))
                            .text_color(tokens.accent_fg),
                    )
                    .child(t!("downloads.start_download").to_string()),
            ),
        )
}

fn render_top_name_card(page: &DownloadsPage, tokens: ThemeTokens) -> impl IntoElement {
    div()
        .w_full()
        .px(px(16.0))
        .py(px(12.0))
        .rounded(LayoutTokens::radius_card())
        .bg(tokens.surface_card)
        .border_1()
        .border_color(tokens.border_card)
        .shadow(tokens.shadow_card())
        .flex()
        .flex_row()
        .items_center()
        .gap(px(14.0))
        .child(
            div()
                .id("dl-install-back")
                .size(px(32.0))
                .rounded(LayoutTokens::radius_sm())
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .hover(move |s| s.bg(tokens.surface_item_hover))
                .on_click(|_, _, cx| {
                    let dl = cx.global::<AppState>().downloads.clone();
                    dl.update(cx, |s, cx| s.select_version(None, cx));
                })
                .child(
                    Icon::new(IconName::ArrowLeft)
                        .size(px(16.0))
                        .text_color(tokens.text_secondary),
                ),
        )
        .child(PixelBlock::new(PixelBlockKind::Grass, 38.0).rounded(px(8.0)))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .child(Input::new(&page.instance_name_input)),
        )
}

fn render_loader_row(
    id: &'static str,
    name: &'static str,
    status_text: &str,
    tokens: ThemeTokens,
) -> impl IntoElement {
    div()
        .id(id)
        .w_full()
        .h(px(52.0))
        .px(px(20.0))
        .rounded(LayoutTokens::radius_card())
        .bg(tokens.surface_card)
        .border_1()
        .border_color(tokens.border_card)
        .shadow(tokens.shadow_card())
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(16.0))
                .child(
                    div()
                        .w(px(108.0))
                        .text_size(px(14.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(tokens.text_secondary)
                        .child(name),
                )
                .child(
                    div()
                        .text_size(px(12.5))
                        .text_color(tokens.text_muted)
                        .child(status_text.to_owned()),
                ),
        )
        .child(
            Icon::new(IconName::ChevronRight)
                .size(px(14.0))
                .text_color(tokens.text_muted.opacity(0.5)),
        )
}

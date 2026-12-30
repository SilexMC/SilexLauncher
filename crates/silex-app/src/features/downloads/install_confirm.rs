//! Minecraft 原版单版本安装配置视图（参考 PCL CE 卡片布局与底部悬浮下载胶囊按钮）。

use gpui_kit::assets::IconName;
use gpui_kit::component::Icon;
use gpui_kit::component::input::Input;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Context, FontWeight, InteractiveElement, IntoElement, ParentElement,
    StatefulInteractiveElement, Styled, Window, div, px,
};
use rust_i18n::t;
use silex_core::instance::LoaderKind;

use crate::features::downloads::DownloadsPage;
use crate::features::downloads::loader::actions as loader_actions;
use crate::features::downloads::loader::picker::{LoaderCardProps, render_loader_card};
use crate::features::downloads::loader::{
    CONFIGURABLE_LOADERS, LoaderListSlot, loader_display_name,
};
use crate::ui::theme::{LayoutTokens, SilexTheme, ThemeTokens};
use crate::ui::widgets::motion::mount_entrance;
use crate::ui::widgets::{InlineHint, PixelBlock, PixelBlockKind, StatusBadge, Tone};

/// 渲染选中原版版本后的安装配置面板（实例名卡 + 四大 Loader 折叠选择器 + 底部悬浮下载胶囊）。
pub(crate) fn render_install_confirm(
    page: &DownloadsPage,
    version_id: &str,
    window: &mut Window,
    cx: &mut Context<DownloadsPage>,
) -> impl IntoElement {
    let tokens = SilexTheme::tokens(cx);
    let (selection, expanded_loader, slots) = {
        let dl_entity = crate::features::downloads::DownloadStoreGlobal::entity(cx);
        let dl = dl_entity.read(cx);
        let mut key = (version_id.to_owned(), "");
        let slots: Vec<(LoaderKind, LoaderListSlot)> = CONFIGURABLE_LOADERS
            .iter()
            .copied()
            .map(|kind| {
                key.1 = loader_display_name(kind);
                let slot = dl.loader_lists.get(&key).cloned().unwrap_or_default();
                (kind, slot)
            })
            .collect();
        (dl.loader_selection.clone(), dl.expanded_loader, slots)
    };
    let summary_label = selection.summary_label();
    let is_forge_optifine =
        matches!(selection.primary, Some((LoaderKind::Forge, _))) && selection.optifine.is_some();

    let scroll_body = div()
        .id("dl-install-scroll")
        .size_full()
        .px(px(LayoutTokens::PAGE_PADDING))
        .pt(px(LayoutTokens::PAGE_PADDING))
        .pb(px(96.0))
        .flex()
        .flex_col()
        .gap(px(12.0))
        .child(render_top_name_card(page, summary_label, tokens))
        .children(slots.into_iter().map(|(kind, slot)| {
            render_loader_card(
                &LoaderCardProps {
                    version_id,
                    kind,
                    slot: &slot,
                    selection: &selection,
                    is_expanded: expanded_loader == Some(kind),
                },
                tokens,
                window,
                cx,
            )
        }))
        .when(is_forge_optifine, |col| {
            col.child(InlineHint::new(
                Tone::Success,
                t!("downloads.loader_forge_optifine_note").to_string(),
            ))
        })
        .overflow_y_scrollbar()
        .id("dl-install-scrollbar");

    let floating_btn = render_floating_install_button(tokens, window, cx);

    div()
        .relative()
        .flex_1()
        .min_h_0()
        .w_full()
        .overflow_hidden()
        .child(scroll_body)
        .child(floating_btn)
}

fn render_floating_install_button(
    tokens: ThemeTokens,
    window: &mut Window,
    cx: &mut Context<DownloadsPage>,
) -> impl IntoElement {
    let (btn_opacity, btn_offset) = mount_entrance("dl-float-install-btn", 14.0, 300, window, cx);

    div()
        .absolute()
        .bottom(px(22.0))
        .left_0()
        .right_0()
        .flex()
        .flex_row()
        .justify_center()
        .opacity(btn_opacity)
        .mb(-btn_offset)
        .child(
            div()
                .id("dl-start-vanilla-install")
                .h(px(46.0))
                .px(px(34.0))
                .rounded_full()
                .bg(tokens.accent)
                .flex()
                .flex_row()
                .items_center()
                .gap(px(8.0))
                .text_size(px(15.0))
                .font_weight(FontWeight::BOLD)
                .text_color(tokens.accent_fg)
                .cursor_pointer()
                .hover(move |s| s.bg(tokens.accent_hover))
                .on_click(cx.listener(|this, _, _, cx| {
                    let instance_name = this.inputs.instance_name.read(cx).value().to_string();
                    let (ver, current_sel) = {
                        let dl_entity = crate::features::downloads::DownloadStoreGlobal::entity(cx);
                        let dl = dl_entity.read(cx);
                        (dl.selected_version_id.clone(), dl.loader_selection.clone())
                    };
                    if let Some(ver_for_install) = ver {
                        loader_actions::start_combined_install(
                            cx,
                            ver_for_install,
                            &instance_name,
                            current_sel,
                        );
                    }
                }))
                .child(
                    Icon::new(IconName::Download)
                        .size(px(16.0))
                        .text_color(tokens.accent_fg),
                )
                .child(t!("downloads.start_download").to_string()),
        )
}

fn render_top_name_card(
    page: &DownloadsPage,
    summary_label: Option<String>,
    tokens: ThemeTokens,
) -> impl IntoElement {
    div()
        .w_full()
        .px(px(18.0))
        .py(px(14.0))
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
                    let dl = crate::features::downloads::DownloadStoreGlobal::entity(cx);
                    dl.update(cx, |s, cx| s.select_version(None, cx));
                })
                .child(
                    Icon::new(IconName::ArrowLeft)
                        .size(px(16.0))
                        .text_color(tokens.text_secondary),
                ),
        )
        .child(PixelBlock::new(PixelBlockKind::Grass, 38.0).rounded(px(6.0)))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .child(Input::new(&page.inputs.instance_name)),
        )
        .when_some(summary_label, |row, label| {
            row.child(StatusBadge::new(label).tone(Tone::Accent))
        })
}

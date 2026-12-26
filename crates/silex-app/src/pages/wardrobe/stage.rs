//! 3D 皮肤衣柜左右两栏布局视图（左侧 3D 舞台控制栏 + 右侧皮肤库网格与拖放导入区）。

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::{Icon, Sizable as _};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Context, ExternalPaths, FontWeight, InteractiveElement, IntoElement, ParentElement,
    StatefulInteractiveElement, Styled, div, px,
};
use rust_i18n::t;
use silex_skin::SkinVariant;

use super::{WardrobePage, account_bar, cards};
use crate::state::{AppState, NavRoute};
use crate::theme::{LayoutTokens, SilexTheme};

impl WardrobePage {
    pub(super) fn render_left_stage(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let tokens = SilexTheme::tokens(cx);
        let variant = self.viewport.read(cx).variant();
        let ssaa = self.viewport.read(cx).ssaa_enabled();
        let cape_enabled = self.viewport.read(cx).cape_enabled();
        let viewport_for_cape = self.viewport.clone();
        let viewport_for_ssaa = self.viewport.clone();
        let viewport_for_reset = self.viewport.clone();

        div()
            .w(px(372.0))
            .flex_shrink_0()
            .h_full()
            .p(px(16.0))
            .rounded(LayoutTokens::radius_hero())
            .bg(tokens.surface_card)
            .border_1()
            .border_color(tokens.border_subtle)
            .flex()
            .flex_col()
            .gap(px(12.0))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(6.0))
                            .px(px(10.0))
                            .py(px(4.0))
                            .rounded(LayoutTokens::radius_pill())
                            .bg(tokens.surface_input)
                            .text_size(px(11.5))
                            .text_color(tokens.text_secondary)
                            .child(Icon::new(IconName::ArrowLeftRight).size(px(13.0)))
                            .child(t!("wardrobe.drag_hint").to_string()),
                    )
                    .child(
                        Button::new("wardrobe-reset-view")
                            .ghost()
                            .xsmall()
                            .icon(IconName::RefreshCw)
                            .label(t!("wardrobe.reset_view").to_string())
                            .on_click(move |_, _, cx| {
                                viewport_for_reset.update(cx, |vp, cx| vp.reset_view(cx));
                            }),
                    ),
            )
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .rounded(LayoutTokens::radius_card())
                    .bg(tokens.surface_input)
                    .border_1()
                    .border_color(tokens.border_subtle)
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(self.viewport.clone()),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap(px(8.0))
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(6.0))
                            .child(
                                Button::new("wardrobe-variant-classic")
                                    .xsmall()
                                    .when(variant == SkinVariant::Classic, |b| b.primary())
                                    .when(variant != SkinVariant::Classic, |b| b.ghost())
                                    .label(t!("wardrobe.variant_classic").to_string())
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.set_active_variant(SkinVariant::Classic, cx);
                                    })),
                            )
                            .child(
                                Button::new("wardrobe-variant-slim")
                                    .xsmall()
                                    .when(variant == SkinVariant::Slim, |b| b.primary())
                                    .when(variant != SkinVariant::Slim, |b| b.ghost())
                                    .label(t!("wardrobe.variant_slim").to_string())
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.set_active_variant(SkinVariant::Slim, cx);
                                    })),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(6.0))
                            .child(
                                Button::new("wardrobe-toggle-cape")
                                    .xsmall()
                                    .when(cape_enabled, |b| b.primary())
                                    .when(!cape_enabled, |b| b.ghost())
                                    .label(t!("wardrobe.cape_label").to_string())
                                    .on_click(move |_, _, cx| {
                                        viewport_for_cape.update(cx, |vp, cx| {
                                            vp.set_cape_enabled(!cape_enabled, cx);
                                        });
                                    }),
                            )
                            .child(
                                Button::new("wardrobe-toggle-ssaa")
                                    .xsmall()
                                    .when(ssaa, |b| b.primary())
                                    .when(!ssaa, |b| b.ghost())
                                    .label(t!("wardrobe.ssaa_label").to_string())
                                    .on_click(move |_, _, cx| {
                                        viewport_for_ssaa
                                            .update(cx, |vp, cx| vp.set_ssaa(!ssaa, cx));
                                    }),
                            ),
                    ),
            )
    }

    pub(super) fn render_right_panel(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let tokens = SilexTheme::tokens(cx);
        let selected_id = self.selected_id;
        let skins = self.skins.clone();
        let preview_paths = self.preview_paths.clone();
        let mut skin_cards = Vec::with_capacity(skins.len());
        for skin in &skins {
            skin_cards.push(cards::render_skin_card(
                skin,
                selected_id == Some(skin.id),
                &preview_paths,
                cx,
            ));
        }

        div()
            .id("wardrobe-right-dropzone")
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .flex_col()
            .gap(px(14.0))
            .on_drop(cx.listener(|this, external: &ExternalPaths, _, cx| {
                this.import_external_paths(external.paths(), cx);
            }))
            .drag_over::<ExternalPaths>(move |style, _, _, _| {
                style
                    .rounded(LayoutTokens::radius_hero())
                    .border_2()
                    .border_color(tokens.accent)
            })
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap(px(12.0))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(4.0))
                            .child(
                                div()
                                    .text_size(px(20.0))
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(tokens.text_strong)
                                    .child(t!("wardrobe.title").to_string()),
                            )
                            .child(
                                div()
                                    .text_size(px(12.5))
                                    .text_color(tokens.text_secondary)
                                    .child(t!("wardrobe.subtitle").to_string()),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(8.0))
                            .child(
                                Button::new("wardrobe-import-png")
                                    .primary()
                                    .small()
                                    .icon(IconName::Plus)
                                    .label(t!("wardrobe.import_skin").to_string())
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.open_import_picker(cx);
                                    })),
                            )
                            .child(
                                Button::new("wardrobe-back-home")
                                    .ghost()
                                    .small()
                                    .icon(IconName::ArrowLeft)
                                    .label(t!("wardrobe.back").to_string())
                                    .on_click(|_, _, cx| {
                                        AppState::set_route(cx, NavRoute::Home);
                                    }),
                            ),
                    ),
            )
            .child(account_bar::render_account_sync_bar(self, cx))
            .child(
                div()
                    .id("wardrobe-skin-grid-scroll")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .pr(px(4.0))
                    .child(
                        div()
                            .w_full()
                            .flex()
                            .flex_row()
                            .flex_wrap()
                            .gap(px(12.0))
                            .children(skin_cards),
                    ),
            )
            .child(cards::render_drop_hint_banner(cx))
    }
}

//! 设置页「下载」分区视图：严格对齐冻结原型图 6（游戏资源获取行为 + 社区资源获取行为）。

use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::Input;
use gpui_kit::component::select::Select;
use gpui_kit::component::switch::Switch;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{Context, FontWeight, IntoElement, ParentElement, Styled, div, px};
use rust_i18n::t;
use silex_core::config::MirrorPolicy;

use crate::app::{AppState, ToastKind};
use crate::features::settings::SettingsPage;
use crate::features::settings::general::{section_card_shell, section_heading};
use crate::features::settings::store::{
    set_auto_select_new_instance, set_mirror_policy, validate_mirror_base_url,
};
use crate::ui::theme::{SilexTheme, ThemeTokens};

/// 渲染「下载」设置区：对齐原型两张设置卡片（游戏资源获取行为 + 社区资源获取行为）。
pub(in crate::features::settings) fn render_download_section(
    page: &SettingsPage,
    cx: &mut Context<SettingsPage>,
) -> impl IntoElement {
    let tokens = SilexTheme::tokens(cx);
    let mirror = cx.global::<AppState>().config.mirror.clone();
    let is_custom_mirror = matches!(mirror, MirrorPolicy::Custom { .. });

    div()
        .flex()
        .flex_col()
        .gap(px(14.0))
        .child(section_heading(
            t!("settings.cat_download").to_string(),
            tokens,
        ))
        .child(render_game_resources_card(
            page,
            is_custom_mirror,
            tokens,
            cx,
        ))
        .child(render_community_resources_card(page, tokens, cx))
}

fn render_game_resources_card(
    page: &SettingsPage,
    is_custom_mirror: bool,
    tokens: ThemeTokens,
    cx: &mut Context<SettingsPage>,
) -> impl IntoElement {
    let fallback_on = page.download.mirror_fallback_official;

    section_card_shell(tokens)
        .gap(px(14.0))
        .child(card_heading(
            t!("settings.dl_game_heading").to_string(),
            tokens,
        ))
        .child(adv_row(
            t!("settings.dl_file_source").to_string(),
            Select::new(&page.download.file_source_select).w_full(),
            tokens,
        ))
        .when(is_custom_mirror, |card| {
            card.child(
                div()
                    .pl(px(136.0))
                    .flex()
                    .flex_col()
                    .gap(px(8.0))
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(8.0))
                            .child(
                                div()
                                    .flex_1()
                                    .child(Input::new(&page.download.mirror_url_input)),
                            )
                            .child(
                                Button::new("set-mirror-apply")
                                    .primary()
                                    .label(t!("settings.mirror_apply").to_string())
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        let raw = this
                                            .download
                                            .mirror_url_input
                                            .read(cx)
                                            .value()
                                            .to_string();
                                        match validate_mirror_base_url(&raw) {
                                            Ok(base_url) => set_mirror_policy(
                                                cx,
                                                MirrorPolicy::Custom {
                                                    base_url,
                                                    fallback_official: this
                                                        .download
                                                        .mirror_fallback_official,
                                                },
                                            ),
                                            Err(msg) => {
                                                AppState::push_toast(cx, ToastKind::Warning, msg);
                                            }
                                        }
                                    })),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .gap(px(12.0))
                            .child(
                                div()
                                    .text_size(px(12.5))
                                    .text_color(tokens.text_secondary)
                                    .child(t!("settings.mirror_fallback_official").to_string()),
                            )
                            .child(
                                Switch::new("set-mirror-fallback-switch")
                                    .checked(fallback_on)
                                    .on_change(cx.listener(|this, checked: &bool, _, cx| {
                                        this.download.mirror_fallback_official = *checked;
                                        let raw = this
                                            .download
                                            .mirror_url_input
                                            .read(cx)
                                            .value()
                                            .to_string();
                                        if let Ok(base_url) = validate_mirror_base_url(&raw) {
                                            set_mirror_policy(
                                                cx,
                                                MirrorPolicy::Custom {
                                                    base_url,
                                                    fallback_official: this
                                                        .download
                                                        .mirror_fallback_official,
                                                },
                                            );
                                        }
                                        cx.notify();
                                    })),
                            ),
                    ),
            )
        })
        .child(adv_row(
            t!("settings.dl_version_list_source").to_string(),
            Select::new(&page.download.version_list_source_select).w_full(),
            tokens,
        ))
        .child(adv_row(
            t!("settings.dl_install_behavior").to_string(),
            div()
                .flex()
                .flex_row()
                .flex_wrap()
                .items_center()
                .gap(px(24.0))
                .child(
                    Checkbox::new("set-dl-auto-select-instance")
                        .label(t!("settings.dl_auto_select_instance").to_string())
                        .checked(page.download.auto_select_new_instance)
                        .on_change(cx.listener(|this, checked: &bool, _, cx| {
                            this.download.auto_select_new_instance = *checked;
                            set_auto_select_new_instance(cx, *checked);
                            cx.notify();
                        })),
                ),
            tokens,
        ))
}

fn render_community_resources_card(
    page: &SettingsPage,
    tokens: ThemeTokens,
    _cx: &mut Context<SettingsPage>,
) -> impl IntoElement {
    section_card_shell(tokens)
        .gap(px(14.0))
        .child(card_heading(
            t!("settings.dl_community_heading").to_string(),
            tokens,
        ))
        .child(adv_row(
            t!("settings.dl_community_source").to_string(),
            Select::new(&page.download.community_source_select).w_full(),
            tokens,
        ))
        .child(adv_row(
            t!("settings.dl_file_name_format").to_string(),
            Select::new(&page.download.community_format_select).w_full(),
            tokens,
        ))
        .child(adv_row(
            t!("settings.dl_mod_list_style").to_string(),
            Select::new(&page.download.mod_list_style_select).w_full(),
            tokens,
        ))
}

fn card_heading(title: String, tokens: ThemeTokens) -> impl IntoElement + use<> {
    div()
        .text_size(px(15.0))
        .font_weight(FontWeight::BOLD)
        .text_color(tokens.text_strong)
        .child(title)
}

fn adv_row(label: String, control: impl IntoElement, tokens: ThemeTokens) -> impl IntoElement {
    div()
        .w_full()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(16.0))
        .child(
            div()
                .w(px(120.0))
                .flex_shrink_0()
                .text_size(px(13.0))
                .text_color(tokens.text_primary)
                .child(label),
        )
        .child(div().flex_1().min_w_0().child(control))
}

//! 设置页「下载」分区视图：严格对齐冻结原型图 6（游戏资源获取行为 + 社区资源获取行为）。

use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::Input;
use gpui_kit::component::select::Select;
use gpui_kit::component::slider::Slider;
use gpui_kit::component::switch::Switch;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Context, FontWeight, IntoElement, ParentElement, SharedString, Styled, div, px,
};
use rust_i18n::t;
use silex_core::config::MirrorPolicy;

use crate::pages::settings::SettingsPage;
use crate::pages::settings::general::{section_card_shell, section_heading};
use crate::state::settings::{set_mirror_policy, validate_mirror_base_url};
use crate::state::{AppState, ToastKind};
use crate::theme::{SilexTheme, ThemeTokens};

/// 渲染「下载」设置区：对齐原型两张设置卡片（游戏资源获取行为 + 社区资源获取行为）。
pub(crate) fn render_download_section(
    page: &SettingsPage,
    cx: &mut Context<SettingsPage>,
) -> impl IntoElement {
    let tokens = SilexTheme::tokens(cx);
    let mono = cx.theme().mono_font_family.clone();
    let (mirror, concurrency) = {
        let cfg = &cx.global::<AppState>().config;
        (cfg.mirror.clone(), cfg.max_concurrent_downloads)
    };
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
            concurrency,
            is_custom_mirror,
            tokens,
            mono.clone(),
            cx,
        ))
        .child(render_community_resources_card(page, tokens, cx))
}

fn render_game_resources_card(
    page: &SettingsPage,
    concurrency: usize,
    is_custom_mirror: bool,
    tokens: ThemeTokens,
    mono: SharedString,
    cx: &mut Context<SettingsPage>,
) -> impl IntoElement {
    let speed_text = if page.download_speed_limit_mb >= 100 {
        t!("settings.dl_speed_unlimited").to_string()
    } else {
        format!("{} MB/s", page.download_speed_limit_mb)
    };
    let fallback_on = page.mirror_fallback_official;

    section_card_shell(tokens)
        .gap(px(14.0))
        .child(card_heading(
            t!("settings.dl_game_heading").to_string(),
            tokens,
        ))
        .child(adv_row(
            t!("settings.dl_file_source").to_string(),
            Select::new(&page.file_source_select).w_full(),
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
                            .child(div().flex_1().child(Input::new(&page.mirror_url_input)))
                            .child(
                                Button::new("set-mirror-apply")
                                    .primary()
                                    .label(t!("settings.mirror_apply").to_string())
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        let raw =
                                            this.mirror_url_input.read(cx).value().to_string();
                                        match validate_mirror_base_url(&raw) {
                                            Ok(base_url) => set_mirror_policy(
                                                cx,
                                                MirrorPolicy::Custom {
                                                    base_url,
                                                    fallback_official: this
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
                                        this.mirror_fallback_official = *checked;
                                        let raw =
                                            this.mirror_url_input.read(cx).value().to_string();
                                        if let Ok(base_url) = validate_mirror_base_url(&raw) {
                                            set_mirror_policy(
                                                cx,
                                                MirrorPolicy::Custom {
                                                    base_url,
                                                    fallback_official: this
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
            Select::new(&page.version_list_source_select).w_full(),
            tokens,
        ))
        .child(adv_row(
            t!("settings.dl_max_conns").to_string(),
            slider_control(
                &page.max_conns_slider,
                format!("{concurrency}"),
                56.0,
                mono.clone(),
                tokens,
            ),
            tokens,
        ))
        .child(adv_row(
            t!("settings.dl_per_file_conns").to_string(),
            slider_control(
                &page.per_file_conns_slider,
                format!("{}", page.max_per_file_conns),
                56.0,
                mono.clone(),
                tokens,
            ),
            tokens,
        ))
        .child(adv_row(
            t!("settings.dl_speed_limit").to_string(),
            slider_control(
                &page.speed_limit_slider,
                speed_text,
                72.0,
                mono,
                tokens,
            ),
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
                        .checked(page.auto_select_new_instance)
                        .on_change(cx.listener(|this, checked: &bool, _, cx| {
                            this.auto_select_new_instance = *checked;
                            cx.notify();
                        })),
                )
                .child(
                    Checkbox::new("set-dl-upgrade-authlib")
                        .label(t!("settings.dl_upgrade_authlib").to_string())
                        .checked(page.upgrade_authlib)
                        .on_change(cx.listener(|this, checked: &bool, _, cx| {
                            this.upgrade_authlib = *checked;
                            cx.notify();
                        })),
                ),
            tokens,
        ))
}

fn render_community_resources_card(
    page: &SettingsPage,
    tokens: ThemeTokens,
    cx: &mut Context<SettingsPage>,
) -> impl IntoElement {
    section_card_shell(tokens)
        .gap(px(14.0))
        .child(card_heading(
            t!("settings.dl_community_heading").to_string(),
            tokens,
        ))
        .child(adv_row(
            t!("settings.dl_community_source").to_string(),
            Select::new(&page.community_source_select).w_full(),
            tokens,
        ))
        .child(adv_row(
            t!("settings.dl_file_name_format").to_string(),
            Select::new(&page.community_format_select).w_full(),
            tokens,
        ))
        .child(adv_row(
            t!("settings.dl_mod_list_style").to_string(),
            Select::new(&page.mod_list_style_select).w_full(),
            tokens,
        ))
        .child(adv_row(
            t!("settings.dl_quick_download").to_string(),
            Select::new(&page.quick_download_select).w_full(),
            tokens,
        ))
        .child(
            div()
                .pt(px(4.0))
                .flex()
                .flex_col()
                .gap(px(10.0))
                .child(
                    Checkbox::new("set-dl-hide-quilt")
                        .label(t!("settings.dl_hide_quilt").to_string())
                        .checked(page.hide_quilt_loader)
                        .on_change(cx.listener(|this, checked: &bool, _, cx| {
                            this.hide_quilt_loader = *checked;
                            cx.notify();
                        })),
                )
                .child(
                    Checkbox::new("set-dl-auto-deps")
                        .label(t!("settings.dl_auto_install_deps").to_string())
                        .checked(page.auto_install_mod_deps)
                        .on_change(cx.listener(|this, checked: &bool, _, cx| {
                            this.auto_install_mod_deps = *checked;
                            cx.notify();
                        })),
                ),
        )
}

fn card_heading(title: String, tokens: ThemeTokens) -> impl IntoElement + use<> {
    div()
        .text_size(px(15.0))
        .font_weight(FontWeight::BOLD)
        .text_color(tokens.text_strong)
        .child(title)
}

fn adv_row(
    label: String,
    control: impl IntoElement,
    tokens: ThemeTokens,
) -> impl IntoElement {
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

fn slider_control(
    state: &gpui_kit::Entity<gpui_kit::component::slider::SliderState>,
    value_text: String,
    val_width: f32,
    mono: SharedString,
    tokens: ThemeTokens,
) -> impl IntoElement {
    div()
        .w_full()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(14.0))
        .child(div().flex_1().min_w_0().child(Slider::new(state)))
        .child(
            div()
                .w(px(val_width))
                .flex_shrink_0()
                .flex()
                .justify_end()
                .font_family(mono)
                .text_size(px(13.0))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(tokens.text_strong)
                .child(value_text),
        )
}

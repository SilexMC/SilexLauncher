//! 设置页「下载」分区视图：镜像策略、自定义镜像基址、并发数与网络代理。

use gpui_kit::component::Disableable;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::Input;
use gpui_kit::component::switch::Switch;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{Context, FontWeight, IntoElement, ParentElement, Styled, div, px};
use rust_i18n::t;
use silex_core::config::{MirrorPolicy, ProxyConfig};

use crate::components::SectionCard;
use crate::pages::settings::SettingsPage;
use crate::pages::settings::general::{choice_pill, section_heading, shadowed_card};
use crate::state::settings::{
    MAX_CONCURRENCY, MIN_CONCURRENCY, set_max_concurrency, set_mirror_policy, set_proxy_config,
    validate_mirror_base_url,
};
use crate::state::{AppState, ToastKind};
use crate::theme::{SilexTheme, ThemeTokens};

/// 渲染「下载」设置区：镜像策略、最大并发数、网络代理。
pub(crate) fn render_download_section(
    page: &SettingsPage,
    cx: &mut Context<SettingsPage>,
) -> impl IntoElement {
    let tokens = SilexTheme::tokens(cx);
    let (mirror, concurrency, proxy) = {
        let cfg = &cx.global::<AppState>().config;
        (
            cfg.mirror.clone(),
            cfg.max_concurrent_downloads,
            cfg.proxy.clone(),
        )
    };
    let is_custom_mirror = matches!(mirror, MirrorPolicy::Custom { .. });
    let is_custom_proxy = matches!(proxy, ProxyConfig::Custom { .. });

    div()
        .flex()
        .flex_col()
        .gap(px(16.0))
        .child(section_heading(
            t!("settings.cat_download").to_string(),
            tokens,
        ))
        .child(shadowed_card(
            render_mirror_card(page, &mirror, is_custom_mirror, tokens, cx),
            tokens,
        ))
        .child(shadowed_card(
            render_concurrency_card(concurrency, tokens),
            tokens,
        ))
        .child(shadowed_card(
            render_proxy_card(page, &proxy, is_custom_proxy, tokens, cx),
            tokens,
        ))
}

fn render_mirror_card(
    page: &SettingsPage,
    mirror: &MirrorPolicy,
    is_custom_mirror: bool,
    tokens: ThemeTokens,
    cx: &mut Context<SettingsPage>,
) -> impl IntoElement {
    let fallback_on = page.mirror_fallback_official;

    SectionCard::new()
        .title(t!("settings.mirror_source").to_string())
        .child(
            div()
                .flex()
                .flex_row()
                .flex_wrap()
                .gap(px(8.0))
                .child(choice_pill(
                    "set-mirror-auto",
                    t!("settings.mirror_auto").to_string(),
                    matches!(mirror, MirrorPolicy::Auto),
                    tokens,
                    |_, _, cx| set_mirror_policy(cx, MirrorPolicy::Auto),
                ))
                .child(choice_pill(
                    "set-mirror-bmclapi",
                    t!("settings.mirror_bmclapi").to_string(),
                    matches!(mirror, MirrorPolicy::BmclapiOnly),
                    tokens,
                    |_, _, cx| set_mirror_policy(cx, MirrorPolicy::BmclapiOnly),
                ))
                .child(choice_pill(
                    "set-mirror-official",
                    t!("settings.mirror_official").to_string(),
                    matches!(mirror, MirrorPolicy::OfficialOnly),
                    tokens,
                    |_, _, cx| set_mirror_policy(cx, MirrorPolicy::OfficialOnly),
                ))
                .child(choice_pill(
                    "set-mirror-custom",
                    t!("settings.mirror_custom").to_string(),
                    is_custom_mirror,
                    tokens,
                    cx.listener(|this, _, _, cx| {
                        let raw = this.mirror_url_input.read(cx).value().to_string();
                        let base_url = validate_mirror_base_url(&raw)
                            .unwrap_or_else(|_| "https://bmclapi2.bangbang93.com".to_owned());
                        set_mirror_policy(
                            cx,
                            MirrorPolicy::Custom {
                                base_url,
                                fallback_official: this.mirror_fallback_official,
                            },
                        );
                    }),
                )),
        )
        .when(is_custom_mirror, |card| {
            card.child(
                div()
                    .pt(px(4.0))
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
                            .pt(px(2.0))
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .gap(px(12.0))
                            .child(
                                div()
                                    .text_size(px(12.5))
                                    .text_color(tokens.text_primary)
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
}

fn render_concurrency_card(concurrency: usize, tokens: ThemeTokens) -> impl IntoElement {
    let presets = [8_usize, 16, 32, 64];

    SectionCard::new()
        .title(t!("settings.concurrency").to_string())
        .subtitle(t!("settings.concurrency_desc").to_string())
        .header_right(
            div()
                .text_size(px(14.0))
                .font_weight(FontWeight::BOLD)
                .text_color(tokens.accent)
                .child(format!("{concurrency}")),
        )
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .flex_wrap()
                .gap(px(8.0))
                .child(
                    Button::new("set-conc-minus")
                        .label("-4")
                        .disabled(concurrency <= MIN_CONCURRENCY)
                        .on_click(move |_, _, cx| {
                            set_max_concurrency(cx, concurrency.saturating_sub(4));
                        }),
                )
                .children(presets.into_iter().map(|val| {
                    choice_pill(
                        ("set-conc-preset", val),
                        val.to_string(),
                        concurrency == val,
                        tokens,
                        move |_, _, cx| set_max_concurrency(cx, val),
                    )
                }))
                .child(
                    Button::new("set-conc-plus")
                        .label("+4")
                        .disabled(concurrency >= MAX_CONCURRENCY)
                        .on_click(move |_, _, cx| {
                            set_max_concurrency(cx, concurrency.saturating_add(4));
                        }),
                ),
        )
}

fn render_proxy_card(
    page: &SettingsPage,
    proxy: &ProxyConfig,
    is_custom_proxy: bool,
    tokens: ThemeTokens,
    cx: &mut Context<SettingsPage>,
) -> impl IntoElement {
    SectionCard::new()
        .title(t!("settings.proxy").to_string())
        .child(
            div()
                .flex()
                .flex_row()
                .flex_wrap()
                .gap(px(8.0))
                .child(choice_pill(
                    "set-proxy-system",
                    t!("settings.proxy_system").to_string(),
                    matches!(proxy, ProxyConfig::System),
                    tokens,
                    |_, _, cx| {
                        let _ = set_proxy_config(cx, ProxyConfig::System);
                    },
                ))
                .child(choice_pill(
                    "set-proxy-direct",
                    t!("settings.proxy_direct").to_string(),
                    matches!(proxy, ProxyConfig::Direct),
                    tokens,
                    |_, _, cx| {
                        let _ = set_proxy_config(cx, ProxyConfig::Direct);
                    },
                ))
                .child(choice_pill(
                    "set-proxy-custom",
                    t!("settings.proxy_custom").to_string(),
                    is_custom_proxy,
                    tokens,
                    cx.listener(|this, _, _, cx| {
                        let raw = this.proxy_url_input.read(cx).value().to_string();
                        let url = if raw.trim().is_empty() {
                            "http://127.0.0.1:7890".to_owned()
                        } else {
                            raw.trim().to_owned()
                        };
                        if let Err(msg) = set_proxy_config(cx, ProxyConfig::Custom { url }) {
                            AppState::push_toast(cx, ToastKind::Warning, msg);
                        }
                    }),
                )),
        )
        .when(is_custom_proxy, |card| {
            card.child(
                div()
                    .pt(px(4.0))
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(8.0))
                    .child(div().flex_1().child(Input::new(&page.proxy_url_input)))
                    .child(
                        Button::new("set-proxy-apply")
                            .primary()
                            .label(t!("settings.proxy_apply").to_string())
                            .on_click(cx.listener(|this, _, _, cx| {
                                let url = this.proxy_url_input.read(cx).value().trim().to_owned();
                                if let Err(msg) = set_proxy_config(cx, ProxyConfig::Custom { url })
                                {
                                    AppState::push_toast(cx, ToastKind::Warning, msg);
                                }
                            })),
                    ),
            )
        })
}

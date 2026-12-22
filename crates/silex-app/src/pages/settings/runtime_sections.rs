//! 设置页「语言」与「Java」运行时分区视图。

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::{ActiveTheme as _, Icon};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Context, Div, FontWeight, Hsla, InteractiveElement, IntoElement, ParentElement,
    PathPromptOptions, SharedString, StatefulInteractiveElement, Styled, div, px,
};
use rust_i18n::t;
use silex_core::java::JavaInstallation;

use crate::components::{EmptyState, SectionCard, StatusBadge, Tone};
use crate::i18n::AppLocale;
use crate::pages::settings::SettingsPage;
use crate::pages::settings::general::{choice_pill, section_heading, shadowed_card};
use crate::state::settings::import_custom_java;
use crate::state::{AppState, ToastKind};
use crate::theme::{LayoutTokens, SilexTheme, ThemeTokens};

fn h_row(gap: f32) -> Div {
    div().flex().flex_row().items_center().gap(px(gap))
}

fn v_col(gap: f32) -> Div {
    div().flex().flex_col().gap(px(gap))
}

fn text_span(text: String, size: f32, weight: FontWeight, color: Hsla) -> Div {
    div()
        .text_size(px(size))
        .font_weight(weight)
        .text_color(color)
        .child(text)
}

fn mono_span(text: String, mono: SharedString, size: f32, weight: FontWeight, color: Hsla) -> Div {
    div()
        .font_family(mono)
        .text_size(px(size))
        .font_weight(weight)
        .text_color(color)
        .child(text)
}

/// 渲染「语言」设置区：中英文即时热切换。
pub(crate) fn render_language_section(cx: &mut Context<SettingsPage>) -> impl IntoElement {
    let tokens = SilexTheme::tokens(cx);
    let current = cx.global::<AppState>().locale;

    v_col(16.0)
        .child(section_heading(
            t!("settings.cat_language").to_string(),
            tokens,
        ))
        .child(shadowed_card(
            SectionCard::new()
                .title(t!("settings.language_label").to_string())
                .subtitle(t!("settings.language_desc").to_string())
                .child(
                    h_row(10.0)
                        .child(choice_pill(
                            "set-lang-zh",
                            "简体中文 (zh-CN)".to_owned(),
                            current == AppLocale::ZhCn,
                            tokens,
                            |_, _, cx| AppState::set_locale(cx, AppLocale::ZhCn),
                        ))
                        .child(choice_pill(
                            "set-lang-en",
                            "English (en-US)".to_owned(),
                            current == AppLocale::EnUs,
                            tokens,
                            |_, _, cx| AppState::set_locale(cx, AppLocale::EnUs),
                        )),
                ),
            tokens,
        ))
}

/// 渲染「Java」设置区：自动/手动模式切换、本机探测列表、重新扫描与外部 `java.exe` 导入验证。
pub(crate) fn render_java_section(
    page: &SettingsPage,
    cx: &mut Context<SettingsPage>,
) -> impl IntoElement {
    let tokens = SilexTheme::tokens(cx);
    let mono = cx.theme().mono_font_family.clone();
    let javas = cx.global::<AppState>().versions.read(cx).javas.clone();

    v_col(16.0)
        .child(section_heading(t!("settings.cat_java").to_string(), tokens))
        .child(shadowed_card(
            SectionCard::new()
                .title(t!("settings.java_title").to_string())
                .subtitle(t!("settings.java_desc").to_string())
                .header_right(render_java_header_actions())
                .child(
                    h_row(8.0)
                        .child(choice_pill(
                            "set-java-mode-auto",
                            t!("settings.java_auto").to_string(),
                            page.java_auto,
                            tokens,
                            cx.listener(|this, _, _, cx| {
                                this.java_auto = true;
                                cx.notify();
                            }),
                        ))
                        .child(choice_pill(
                            "set-java-mode-manual",
                            t!("settings.java_manual").to_string(),
                            !page.java_auto,
                            tokens,
                            cx.listener(|this, _, _, cx| {
                                this.java_auto = false;
                                cx.notify();
                            }),
                        )),
                )
                .child(render_java_list(page, javas, tokens, mono, cx)),
            tokens,
        ))
}

fn render_java_header_actions() -> impl IntoElement {
    h_row(8.0)
        .child(
            Button::new("set-java-rescan")
                .icon(IconName::RefreshCw)
                .label(t!("settings.java_rescan").to_string())
                .on_click(|_, _, cx| {
                    let versions = cx.global::<AppState>().versions.clone();
                    versions.update(cx, |s, cx| s.refresh_javas(cx));
                    AppState::push_toast(
                        cx,
                        ToastKind::Info,
                        t!("settings.java_rescan_started").to_string(),
                    );
                }),
        )
        .child(
            Button::new("set-java-import")
                .primary()
                .icon(IconName::FolderOpen)
                .label(t!("settings.java_import").to_string())
                .on_click(|_, _, cx| {
                    let receiver = cx.prompt_for_paths(PathPromptOptions {
                        files: true,
                        directories: false,
                        multiple: false,
                        prompt: None,
                    });
                    cx.spawn(async move |cx| {
                        if let Ok(Ok(Some(paths))) = receiver.await
                            && let Some(file) = paths.into_iter().next()
                        {
                            cx.update(|cx| import_custom_java(cx, file));
                        }
                    })
                    .detach();
                }),
        )
}

fn render_java_list(
    page: &SettingsPage,
    javas: Vec<JavaInstallation>,
    tokens: ThemeTokens,
    mono: SharedString,
    cx: &mut Context<SettingsPage>,
) -> impl IntoElement {
    if javas.is_empty() {
        return EmptyState::new(IconName::Coffee, t!("settings.java_title").to_string())
            .description(t!("settings.java_empty").to_string())
            .into_any_element();
    }

    v_col(8.0)
        .children(javas.into_iter().enumerate().map(|(idx, java)| {
            let arch_label = format!("{:?}", java.arch);
            let exec_path = java.executable.clone();
            let selected =
                !page.java_auto && page.selected_java_path.as_ref() == Some(&java.executable);
            let title_color = if selected {
                tokens.accent
            } else {
                tokens.text_strong
            };

            v_col(4.0)
                .id(("set-java-item", idx))
                .w_full()
                .px(px(12.0))
                .py(px(10.0))
                .rounded(LayoutTokens::radius_sm())
                .bg(if selected {
                    tokens.accent_soft
                } else {
                    tokens.surface_card_hover
                })
                .border_1()
                .border_color(if selected {
                    tokens.accent
                } else {
                    tokens.border_subtle
                })
                .cursor_pointer()
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.java_auto = false;
                    this.selected_java_path = Some(exec_path.clone());
                    cx.notify();
                }))
                .child(
                    h_row(8.0)
                        .justify_between()
                        .child(
                            h_row(8.0)
                                .child(text_span(
                                    format!("Java {}", java.major_version),
                                    13.0,
                                    FontWeight::SEMIBOLD,
                                    title_color,
                                ))
                                .child(text_span(
                                    java.raw_version,
                                    12.0,
                                    FontWeight::NORMAL,
                                    tokens.text_secondary,
                                )),
                        )
                        .child(
                            h_row(6.0)
                                .when(selected, |row| {
                                    row.child(
                                        Icon::new(IconName::Check)
                                            .size(px(14.0))
                                            .text_color(tokens.accent),
                                    )
                                })
                                .child(StatusBadge::new(arch_label).tone(Tone::Neutral)),
                        ),
                )
                .child(mono_span(
                    java.executable.display().to_string(),
                    mono.clone(),
                    11.5,
                    FontWeight::NORMAL,
                    tokens.text_muted,
                ))
        }))
        .into_any_element()
}

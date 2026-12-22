//! 设置页「语言」、「性能」与「Java」三个运行时分区视图。

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::{
    Context, FontWeight, IntoElement, ParentElement, PathPromptOptions, Styled, div, px,
};
use rust_i18n::t;

use crate::components::{EmptyState, SectionCard, StatusBadge, Tone};
use crate::i18n::AppLocale;
use crate::pages::settings::SettingsPage;
use crate::pages::settings::general::{choice_pill, section_heading};
use crate::state::settings::import_custom_java;
use crate::state::{AppState, NavRoute, ToastKind};
use crate::theme::{LayoutTokens, SilexTheme};

/// 渲染「语言」设置区：中英文即时热切换。
pub(crate) fn render_language_section(cx: &mut Context<SettingsPage>) -> impl IntoElement {
    let tokens = SilexTheme::tokens(cx);
    let current = cx.global::<AppState>().locale;

    div()
        .flex()
        .flex_col()
        .gap(px(16.0))
        .child(section_heading(
            t!("settings.cat_language").to_string(),
            tokens,
        ))
        .child(
            SectionCard::new()
                .title(t!("settings.language_label").to_string())
                .subtitle(t!("settings.language_desc").to_string())
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .gap(px(10.0))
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
        )
}

/// 渲染「性能」设置区：全局内存自动策略说明与实例覆写入口。
pub(crate) fn render_performance_section(cx: &mut Context<SettingsPage>) -> impl IntoElement {
    let tokens = SilexTheme::tokens(cx);

    div()
        .flex()
        .flex_col()
        .gap(px(16.0))
        .child(section_heading(
            t!("settings.cat_performance").to_string(),
            tokens,
        ))
        .child(
            SectionCard::new()
                .title(t!("settings.performance_title").to_string())
                .subtitle(t!("settings.performance_desc").to_string())
                .header_right(
                    StatusBadge::new(t!("settings.memory_auto").to_string())
                        .tone(Tone::Accent)
                        .with_dot(),
                )
                .child(
                    div().flex().flex_row().child(
                        Button::new("set-perf-open-versions")
                            .primary()
                            .label(t!("settings.performance_open_versions").to_string())
                            .on_click(|_, _, cx| AppState::set_route(cx, NavRoute::Versions)),
                    ),
                ),
        )
}

/// 渲染「Java」设置区：本机探测列表、重新扫描与外部 `java.exe` 导入验证。
pub(crate) fn render_java_section(cx: &mut Context<SettingsPage>) -> impl IntoElement {
    let tokens = SilexTheme::tokens(cx);
    let javas = cx.global::<AppState>().versions.read(cx).javas.clone();

    div()
        .flex()
        .flex_col()
        .gap(px(16.0))
        .child(section_heading(t!("settings.cat_java").to_string(), tokens))
        .child(
            SectionCard::new()
                .title(t!("settings.java_title").to_string())
                .subtitle(t!("settings.java_desc").to_string())
                .header_right(
                    div()
                        .flex()
                        .flex_row()
                        .gap(px(8.0))
                        .child(
                            Button::new("set-java-rescan")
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
                        ),
                )
                .child(if javas.is_empty() {
                    EmptyState::new(IconName::Settings, t!("settings.java_title").to_string())
                        .description(t!("settings.java_empty").to_string())
                        .into_any_element()
                } else {
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(8.0))
                        .children(javas.into_iter().map(|java| {
                            let arch_label = format!("{:?}", java.arch);
                            div()
                                .w_full()
                                .px(px(12.0))
                                .py(px(10.0))
                                .rounded(LayoutTokens::radius_sm())
                                .bg(tokens.surface_card_hover)
                                .border_1()
                                .border_color(tokens.border_subtle)
                                .flex()
                                .flex_col()
                                .gap(px(4.0))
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
                                                .gap(px(8.0))
                                                .child(
                                                    div()
                                                        .text_size(px(13.0))
                                                        .font_weight(FontWeight::SEMIBOLD)
                                                        .text_color(tokens.text_strong)
                                                        .child(format!(
                                                            "Java {}",
                                                            java.major_version
                                                        )),
                                                )
                                                .child(
                                                    div()
                                                        .text_size(px(12.0))
                                                        .text_color(tokens.text_secondary)
                                                        .child(java.raw_version),
                                                ),
                                        )
                                        .child(StatusBadge::new(arch_label).tone(Tone::Neutral)),
                                )
                                .child(
                                    div()
                                        .text_size(px(11.5))
                                        .text_color(tokens.text_muted)
                                        .child(java.executable.display().to_string()),
                                )
                        }))
                        .into_any_element()
                }),
        )
}

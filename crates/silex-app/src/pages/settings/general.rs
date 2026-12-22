//! 设置页「通用」分区视图及设置页共用小积木。

use gpui_kit::assets::IconName;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::switch::Switch;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Context, Div, FontWeight, InteractiveElement, IntoElement, ParentElement, PathPromptOptions,
    SharedString, StatefulInteractiveElement, Styled, div, px,
};
use rust_i18n::t;

use crate::pages::settings::SettingsPage;
use crate::state::AppState;
use crate::state::launch::focus_log_window_or_toast;
use crate::state::versions::actions as version_actions;
use crate::theme::{LayoutTokens, SilexTheme, ThemeTokens};

/// 渲染「通用」设置区：严格对齐冻结原型图 4（无版本隔离选项，保留打开目录与切换目录）。
pub(crate) fn render_general_section(
    page: &SettingsPage,
    cx: &mut Context<SettingsPage>,
) -> impl IntoElement {
    let tokens = SilexTheme::tokens(cx);
    let mono = cx.theme().mono_font_family.clone();
    let (mc_dir, data_dir) = {
        let app = cx.global::<AppState>();
        (
            app.config.minecraft_dir.clone(),
            app.paths.as_ref().map(|p| p.data_dir.clone()),
        )
    };
    let mc_dir_open = mc_dir.clone();
    let mc_dir_name = mc_dir
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .filter(|n| !n.is_empty())
        .unwrap_or_else(|| ".minecraft".to_owned());
    let logs_path_text = data_dir
        .as_ref()
        .map(|p| p.display().to_string())
        .unwrap_or_else(|| t!("common.empty").to_string());
    let diagnostic_on = page.diagnostic_log;

    div()
        .flex()
        .flex_col()
        .gap(px(14.0))
        .child(section_heading(
            t!("settings.cat_general").to_string(),
            tokens,
        ))
        .child(group_title(t!("settings.mc_dir_group").to_string(), tokens))
        .child(
            section_card_shell(tokens)
                .child(
                    div()
                        .w_full()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap(px(16.0))
                        .child(
                            div()
                                .text_size(px(13.5))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(tokens.text_primary)
                                .child(t!("settings.mc_dir_list").to_string()),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(8.0))
                                .child(
                                    Button::new("set-open-mc-dir")
                                        .icon(IconName::FolderOpen)
                                        .label(t!("common.open_folder").to_string())
                                        .on_click(move |_, _, _| {
                                            AppState::open_folder(&mc_dir_open);
                                        }),
                                )
                                .child(
                                    Button::new("set-switch-mc-dir")
                                        .primary()
                                        .icon(IconName::FolderOpen)
                                        .label(t!("settings.switch_dir").to_string())
                                        .on_click(|_, _, cx| {
                                            let receiver = cx.prompt_for_paths(PathPromptOptions {
                                                files: false,
                                                directories: true,
                                                multiple: false,
                                                prompt: None,
                                            });
                                            cx.spawn(async move |cx| {
                                                if let Ok(Ok(Some(paths))) = receiver.await
                                                    && let Some(dir) = paths.into_iter().next()
                                                {
                                                    cx.update(|cx| {
                                                        version_actions::switch_minecraft_dir(
                                                            cx, dir,
                                                        );
                                                    });
                                                }
                                            })
                                            .detach();
                                        }),
                                ),
                        ),
                )
                .child(
                    div()
                        .w_full()
                        .px(px(14.0))
                        .py(px(12.0))
                        .rounded(px(10.0))
                        .bg(tokens.accent_soft)
                        .border_1()
                        .border_color(tokens.accent)
                        .flex()
                        .flex_col()
                        .gap(px(4.0))
                        .child(
                            div()
                                .text_size(px(13.5))
                                .font_weight(FontWeight::BOLD)
                                .text_color(tokens.text_strong)
                                .child(mc_dir_name),
                        )
                        .child(
                            div()
                                .font_family(mono.clone())
                                .text_size(px(12.0))
                                .text_color(tokens.text_secondary)
                                .child(mc_dir.display().to_string()),
                        ),
                ),
        )
        .child(group_title(t!("settings.logs_group").to_string(), tokens))
        .child(
            section_card_shell(tokens)
                .child(
                    div()
                        .text_size(px(13.5))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(tokens.text_primary)
                        .child(t!("settings.logs_dir").to_string()),
                )
                .child(readonly_path_box(logs_path_text, mono, tokens))
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(10.0))
                        .when_some(data_dir, |row, dir| {
                            row.child(
                                Button::new("set-open-data-dir")
                                    .label(t!("common.open_folder").to_string())
                                    .on_click(move |_, _, _| AppState::open_folder(&dir)),
                            )
                        })
                        .child(
                            Button::new("set-open-logs")
                                .label(t!("settings.open_logs_window").to_string())
                                .on_click(|_, _, cx| focus_log_window_or_toast(cx)),
                        ),
                )
                .child(
                    div()
                        .w_full()
                        .pt(px(12.0))
                        .border_t_1()
                        .border_color(tokens.border_subtle)
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap(px(16.0))
                        .child(
                            div()
                                .text_size(px(13.5))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(tokens.text_primary)
                                .child(t!("settings.diagnostic_log").to_string()),
                        )
                        .child(
                            Switch::new("set-diagnostic-log-switch")
                                .checked(diagnostic_on)
                                .on_change(cx.listener(|this, checked: &bool, _, cx| {
                                    this.diagnostic_log = *checked;
                                    cx.notify();
                                })),
                        ),
                ),
        )
}

/// 为设置卡片包裹统一卡片投影容器。
pub(crate) fn shadowed_card(card: impl IntoElement, tokens: ThemeTokens) -> impl IntoElement {
    div()
        .rounded(LayoutTokens::radius_card())
        .shadow(tokens.shadow_card())
        .child(card)
}

/// 原型标准设置卡片容器（`16px 18px` 内边距、`12px` 垂直间距、统一描边与投影）。
pub(crate) fn section_card_shell(tokens: ThemeTokens) -> Div {
    div()
        .w_full()
        .px(px(18.0))
        .py(px(16.0))
        .rounded(LayoutTokens::radius_card())
        .bg(tokens.surface_card)
        .border_1()
        .border_color(tokens.border_card)
        .shadow(tokens.shadow_card())
        .flex()
        .flex_col()
        .gap(px(12.0))
}

/// 设置分组小标题（位于卡片外上方，对齐原型 `.set-group-title`）。
pub(crate) fn group_title(title: String, tokens: ThemeTokens) -> impl IntoElement + use<> {
    div()
        .pt(px(4.0))
        .text_size(px(13.5))
        .font_weight(FontWeight::BOLD)
        .text_color(tokens.text_secondary)
        .child(title)
}

/// 分区页顶部一级标题。
pub(crate) fn section_heading(title: String, tokens: ThemeTokens) -> impl IntoElement + use<> {
    div()
        .pb(px(2.0))
        .text_size(px(22.0))
        .font_weight(FontWeight::BOLD)
        .text_color(tokens.text_strong)
        .child(title)
}

/// 统一选项胶囊按钮。
pub(crate) fn choice_pill(
    id: impl Into<gpui_kit::ElementId>,
    label: String,
    active: bool,
    tokens: ThemeTokens,
    on_click: impl Fn(&gpui_kit::ClickEvent, &mut gpui_kit::Window, &mut gpui_kit::App) + 'static,
) -> impl IntoElement {
    div()
        .id(id.into())
        .h(px(LayoutTokens::CONTROL_H))
        .px(px(12.0))
        .rounded(LayoutTokens::radius_sm())
        .bg(if active {
            tokens.accent_soft
        } else {
            tokens.surface_card_hover
        })
        .border_1()
        .border_color(if active {
            tokens.accent
        } else {
            tokens.border_card
        })
        .flex()
        .items_center()
        .text_size(px(12.5))
        .font_weight(if active {
            FontWeight::SEMIBOLD
        } else {
            FontWeight::NORMAL
        })
        .text_color(if active {
            tokens.accent
        } else {
            tokens.text_primary
        })
        .cursor_pointer()
        .on_click(on_click)
        .child(label)
}

fn readonly_path_box(
    path: String,
    mono: SharedString,
    tokens: ThemeTokens,
) -> impl IntoElement + use<> {
    div()
        .w_full()
        .px(px(13.0))
        .py(px(10.0))
        .rounded(LayoutTokens::radius_sm())
        .bg(tokens.surface_item)
        .border_1()
        .border_color(tokens.border_subtle)
        .font_family(mono)
        .text_size(px(12.0))
        .text_color(tokens.text_primary)
        .child(path)
}

//! 设置页「通用」分区视图及设置页共用小积木。

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Context, FontWeight, InteractiveElement, IntoElement, ParentElement, PathPromptOptions,
    StatefulInteractiveElement, Styled, div, px,
};
use rust_i18n::t;
use silex_core::config::IsolationPolicy;

use crate::components::SectionCard;
use crate::pages::settings::SettingsPage;
use crate::state::AppState;
use crate::state::launch::focus_log_window_or_toast;
use crate::state::settings::set_global_isolation;
use crate::state::versions::actions as version_actions;
use crate::theme::{LayoutTokens, SilexTheme, ThemeTokens};

/// 渲染「通用」设置区：游戏目录、全局版本隔离、启动器数据与日志。
pub(crate) fn render_general_section(cx: &mut Context<SettingsPage>) -> impl IntoElement {
    let tokens = SilexTheme::tokens(cx);
    let (mc_dir, isolation, data_dir) = {
        let app = cx.global::<AppState>();
        (
            app.config.minecraft_dir.clone(),
            app.config.isolation,
            app.paths.as_ref().map(|p| p.data_dir.clone()),
        )
    };
    let mc_dir_open = mc_dir.clone();

    div()
        .flex()
        .flex_col()
        .gap(px(16.0))
        .child(section_heading(
            t!("settings.cat_general").to_string(),
            tokens,
        ))
        .child(shadowed_card(
            SectionCard::new()
                .title(t!("settings.mc_dir").to_string())
                .subtitle(t!("settings.mc_dir_desc").to_string())
                .header_right(
                    div()
                        .flex()
                        .flex_row()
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
                                                version_actions::switch_minecraft_dir(cx, dir);
                                            });
                                        }
                                    })
                                    .detach();
                                }),
                        ),
                )
                .child(readonly_path_box(mc_dir.display().to_string(), tokens)),
            tokens,
        ))
        .child(shadowed_card(
            SectionCard::new()
                .title(t!("settings.isolation_title").to_string())
                .subtitle(t!("settings.isolation_desc").to_string())
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .gap(px(8.0))
                        .child(choice_pill(
                            "set-iso-isolated",
                            t!("settings.isolation_isolated").to_string(),
                            isolation == IsolationPolicy::Isolated,
                            tokens,
                            |_, _, cx| set_global_isolation(cx, IsolationPolicy::Isolated),
                        ))
                        .child(choice_pill(
                            "set-iso-shared",
                            t!("settings.isolation_shared").to_string(),
                            isolation == IsolationPolicy::Shared,
                            tokens,
                            |_, _, cx| set_global_isolation(cx, IsolationPolicy::Shared),
                        )),
                ),
            tokens,
        ))
        .child(shadowed_card(
            SectionCard::new()
                .title(t!("settings.logs_dir").to_string())
                .header_right(
                    div()
                        .flex()
                        .flex_row()
                        .gap(px(8.0))
                        .when_some(data_dir.clone(), |row, dir| {
                            row.child(
                                Button::new("set-open-data-dir")
                                    .icon(IconName::FolderOpen)
                                    .label(t!("common.open_folder").to_string())
                                    .on_click(move |_, _, _| AppState::open_folder(&dir)),
                            )
                        })
                        .child(
                            Button::new("set-open-logs")
                                .icon(IconName::Terminal)
                                .label(t!("settings.open_logs_window").to_string())
                                .on_click(|_, _, cx| focus_log_window_or_toast(cx)),
                        ),
                )
                .child(readonly_path_box(
                    data_dir
                        .map(|p| p.display().to_string())
                        .unwrap_or_else(|| t!("common.empty").to_string()),
                    tokens,
                )),
            tokens,
        ))
}

/// 为设置卡片包裹统一卡片投影容器。
pub(crate) fn shadowed_card(card: impl IntoElement, tokens: ThemeTokens) -> impl IntoElement {
    div()
        .rounded(LayoutTokens::radius_card())
        .shadow(tokens.shadow_card())
        .child(card)
}

/// 分区页顶部一级标题。
pub(crate) fn section_heading(title: String, tokens: ThemeTokens) -> impl IntoElement + use<> {
    div()
        .text_size(px(20.0))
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

fn readonly_path_box(path: String, tokens: ThemeTokens) -> impl IntoElement + use<> {
    div()
        .w_full()
        .px(px(12.0))
        .py(px(9.0))
        .rounded(LayoutTokens::radius_sm())
        .bg(tokens.surface_input)
        .border_1()
        .border_color(tokens.border_subtle)
        .text_size(px(12.0))
        .text_color(tokens.text_secondary)
        .child(path)
}

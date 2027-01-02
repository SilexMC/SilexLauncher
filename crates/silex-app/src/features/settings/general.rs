//! 设置页「通用」分区视图及设置页共用小积木。

mod appearance;
mod download;

pub(super) use appearance::render_theme_section;
pub(super) use download::render_download_section;

use std::path::PathBuf;

use gpui_kit::assets::IconName;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::switch::Switch;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Context, Div, FontWeight, InteractiveElement as _, IntoElement, ParentElement, SharedString,
    StatefulInteractiveElement as _, Styled, div, px,
};
use rust_i18n::t;
use silex_core::config::CloseWindowAction;

use crate::app::AppState;
use crate::features::session::focus_log_window_or_toast;
use crate::features::settings::store::{
    set_close_window_action, set_diagnostic_log, set_show_header_log_button,
};
use crate::features::settings::{SettingsPage, storage};
use crate::ui::theme::{LayoutTokens, SilexTheme, ThemeTokens};

/// 渲染「通用」设置区：包含 Minecraft 目录、全局资源库统计/GC 与启动器日志。
pub(super) fn render_general_section(
    page: &SettingsPage,
    cx: &mut Context<SettingsPage>,
) -> impl IntoElement {
    let tokens = SilexTheme::tokens(cx);
    let mono = cx.theme().mono_font_family.clone();
    let (mc_dir, instances_dir, shared_dir, data_dir, close_window_action, show_header_log_button) = {
        let app = cx.global::<AppState>();
        let layout = app.config.storage_layout();
        (
            app.config.minecraft_dir.clone(),
            layout.instances_dir(),
            layout.shared_dir(),
            app.paths.as_ref().map(|p| p.data_dir.clone()),
            app.config.close_window_action,
            app.config.show_header_log_button,
        )
    };

    div()
        .flex()
        .flex_col()
        .gap(px(14.0))
        .child(section_heading(
            t!("settings.cat_general").to_string(),
            tokens,
        ))
        .child(group_title(t!("settings.mc_dir_group").to_string(), tokens))
        .child(render_mc_dir_card(
            mc_dir,
            instances_dir,
            shared_dir,
            mono.clone(),
            tokens,
        ))
        .child(group_title(
            t!("settings.storage_group").to_string(),
            tokens,
        ))
        .child(storage::render_resource_library_card(cx))
        .child(storage::render_remote_cache_card(page, cx))
        .child(group_title(
            t!("settings.window_behavior_group").to_string(),
            tokens,
        ))
        .child(render_window_behavior_card(close_window_action, tokens, cx))
        .child(group_title(t!("settings.logs_group").to_string(), tokens))
        .child(render_logs_card(
            data_dir,
            show_header_log_button,
            page.general.diagnostic_log,
            mono,
            tokens,
            cx,
        ))
}

/// 渲染窗口行为子卡片（点击主窗口关闭按钮时的动作策略）。
fn render_window_behavior_card(
    cur_action: CloseWindowAction,
    tokens: ThemeTokens,
    cx: &mut Context<SettingsPage>,
) -> impl IntoElement {
    let options = [
        (
            "set-close-action-tray",
            CloseWindowAction::HideToTray,
            t!("settings.close_action_tray").to_string(),
        ),
        (
            "set-close-action-minimize",
            CloseWindowAction::Minimize,
            t!("settings.close_action_minimize").to_string(),
        ),
        (
            "set-close-action-quit",
            CloseWindowAction::Quit,
            t!("settings.close_action_quit").to_string(),
        ),
    ];

    section_card_shell(tokens).child(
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
                    .child(t!("settings.close_window_action").to_string()),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(6.0))
                    .children(options.into_iter().map(|(id, action, label)| {
                        let btn = Button::new(id).label(label).on_click(cx.listener(
                            move |_, _, _, cx| {
                                set_close_window_action(cx, action);
                                cx.notify();
                            },
                        ));
                        if cur_action == action {
                            btn.primary()
                        } else {
                            btn
                        }
                    })),
            ),
    )
}

/// 渲染当前 Minecraft 根目录及常用子目录卡片（对齐 `storage.rs` 视觉层级）。
fn render_mc_dir_card(
    mc_dir: PathBuf,
    instances_dir: PathBuf,
    shared_dir: PathBuf,
    mono: SharedString,
    tokens: ThemeTokens,
) -> impl IntoElement {
    let mc_dir_name = mc_dir
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .filter(|n| !n.is_empty())
        .unwrap_or_else(|| ".minecraft".to_owned());
    let mc_dir_display = mc_dir.display().to_string();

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
                        .child(mc_dir_name),
                )
                .child(render_mc_dir_actions(mc_dir)),
        )
        .child(readonly_path_box(mc_dir_display, mono.clone(), tokens))
        .child(
            div()
                .w_full()
                .flex()
                .flex_row()
                .gap(px(10.0))
                .child(layout_dir_tile(
                    "set-open-instances-dir",
                    "instances/",
                    t!("settings.mc_dir_layout_instances").to_string(),
                    instances_dir,
                    mono.clone(),
                    tokens,
                ))
                .child(layout_dir_tile(
                    "set-open-shared-dir",
                    "shared/",
                    t!("settings.mc_dir_layout_shared").to_string(),
                    shared_dir,
                    mono,
                    tokens,
                )),
        )
}

fn layout_dir_tile(
    id: &'static str,
    dir_name: &'static str,
    desc: String,
    target_dir: PathBuf,
    mono: SharedString,
    tokens: ThemeTokens,
) -> impl IntoElement {
    div()
        .id(id)
        .flex_1()
        .min_w_0()
        .px(px(12.0))
        .py(px(10.0))
        .rounded(LayoutTokens::radius_sm())
        .bg(tokens.surface_item)
        .border_1()
        .border_color(tokens.border_subtle)
        .cursor_pointer()
        .hover(move |s| {
            s.bg(tokens.surface_item_hover)
                .border_color(tokens.border_strong)
        })
        .on_click(move |_, _, _| {
            AppState::open_folder(&target_dir);
        })
        .flex()
        .flex_col()
        .gap(px(4.0))
        .child(
            div()
                .w_full()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .gap(px(8.0))
                .child(
                    div()
                        .font_family(mono)
                        .text_size(px(12.5))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(tokens.text_strong)
                        .child(dir_name),
                )
                .child(
                    gpui_kit::component::Icon::new(IconName::FolderOpen)
                        .size(px(13.0))
                        .text_color(tokens.text_muted),
                ),
        )
        .child(
            div()
                .text_size(px(11.0))
                .text_color(tokens.text_muted)
                .child(desc),
        )
}

/// 渲染游戏目录卡片右上角的打开目录按钮。
fn render_mc_dir_actions(mc_dir_open: PathBuf) -> impl IntoElement {
    Button::new("set-open-mc-dir")
        .icon(IconName::FolderOpen)
        .label(t!("common.open_folder").to_string())
        .on_click(move |_, _, _| {
            AppState::open_folder(&mc_dir_open);
        })
}

/// 渲染启动器日志目录、顶栏日志按钮显隐与诊断日志开关子卡片。
fn render_logs_card(
    data_dir: Option<PathBuf>,
    show_header_log_button: bool,
    diagnostic_on: bool,
    mono: SharedString,
    tokens: ThemeTokens,
    cx: &mut Context<SettingsPage>,
) -> impl IntoElement {
    let logs_path_text = data_dir
        .as_ref()
        .map(|p| p.display().to_string())
        .unwrap_or_else(|| t!("common.empty").to_string());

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
                        .child(t!("settings.show_header_log_button").to_string()),
                )
                .child(
                    Switch::new("set-show-header-log-btn-switch")
                        .checked(show_header_log_button)
                        .on_change(cx.listener(|_, checked: &bool, _, cx| {
                            set_show_header_log_button(cx, *checked);
                            cx.notify();
                        })),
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
                            let enabled = *checked;
                            this.general.diagnostic_log = enabled;
                            set_diagnostic_log(cx, enabled);
                            cx.notify();
                        })),
                ),
        )
}

/// 为设置卡片包裹统一卡片投影容器。
pub(in crate::features::settings) fn shadowed_card(
    card: impl IntoElement,
    tokens: ThemeTokens,
) -> impl IntoElement {
    div()
        .rounded(LayoutTokens::radius_card())
        .shadow(tokens.shadow_card())
        .child(card)
}

/// 原型标准设置卡片容器（`16px 18px` 内边距、`12px` 垂直间距、统一描边与投影）。
pub(in crate::features::settings) fn section_card_shell(tokens: ThemeTokens) -> Div {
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
pub(in crate::features::settings) fn group_title(
    title: String,
    tokens: ThemeTokens,
) -> impl IntoElement + use<> {
    div()
        .pt(px(4.0))
        .text_size(px(13.5))
        .font_weight(FontWeight::BOLD)
        .text_color(tokens.text_secondary)
        .child(title)
}

/// 分区页顶部一级标题。
pub(in crate::features::settings) fn section_heading(
    title: String,
    tokens: ThemeTokens,
) -> impl IntoElement + use<> {
    div()
        .pb(px(2.0))
        .text_size(px(22.0))
        .font_weight(FontWeight::BOLD)
        .text_color(tokens.text_strong)
        .child(title)
}

pub(in crate::features::settings) fn readonly_path_box(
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

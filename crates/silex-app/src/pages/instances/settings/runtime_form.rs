//! 实例设置页「方案 A 隔离说明、Java、内存/窗口、JVM 参数与确认删除」表单。

use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::Input;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Context, FontWeight, InteractiveElement, IntoElement, ParentElement, PathPromptOptions,
    StatefulInteractiveElement, Styled, div, px,
};
use rust_i18n::t;
use silex_core::config::InstanceIsolationOverride;
use silex_core::instance::InstanceRecord;
use silex_core::java::JavaInstallation;

use crate::components::{InlineHint, SectionCard, StatusBadge, Tone};
use crate::pages::instances::InstancesPage;
use crate::pages::instances::settings::{field_label, option_chip};
use crate::state::instances::actions as version_actions;
use crate::state::{AppState, ToastKind};
use crate::theme::{LayoutTokens, SilexTheme, ThemeTokens};

/// 渲染单实例运行参数覆写卡片（恒定方案 A 完全隔离）。
pub(crate) fn render_runtime_form(
    page: &InstancesPage,
    inst: &InstanceRecord,
    javas: &[JavaInstallation],
    confirm_delete: bool,
    cx: &mut Context<InstancesPage>,
) -> impl IntoElement {
    SectionCard::new()
        .title(t!("versions.runtime_title").to_string())
        .child(render_plan_a_isolation_block(cx))
        .child(render_java_block(page, javas, cx))
        .child(render_memory_and_window_block(page, cx))
        .child(render_jvm_args_block(page, cx))
        .child(render_actions_bar(inst, confirm_delete, cx))
}

fn render_plan_a_isolation_block(cx: &mut Context<InstancesPage>) -> impl IntoElement {
    let tokens = SilexTheme::tokens(cx);
    div()
        .flex()
        .flex_col()
        .gap(px(6.0))
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(8.0))
                .child(field_label(t!("versions.isolation").to_string(), tokens))
                .child(
                    StatusBadge::new(t!("versions.isolation_plan_a_badge").to_string())
                        .tone(Tone::Accent),
                ),
        )
        .child(InlineHint::new(
            Tone::Info,
            t!("versions.isolation_plan_a_desc").to_string(),
        ))
}

fn render_java_block(
    page: &InstancesPage,
    javas: &[JavaInstallation],
    cx: &mut Context<InstancesPage>,
) -> impl IntoElement {
    let tokens = SilexTheme::tokens(cx);
    let manual = page.draft.manual_java;
    let modes = [
        ("inst-java-global", false, t!("versions.java_follow_global")),
        ("inst-java-manual", true, t!("versions.java_manual")),
    ];

    div()
        .flex()
        .flex_col()
        .gap(px(8.0))
        .child(field_label(t!("versions.java").to_string(), tokens))
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(8.0))
                .children(modes.into_iter().map(|(id, is_manual, label)| {
                    option_chip(id, label.to_string(), manual == is_manual, tokens).on_click(
                        cx.listener(move |this, _, _, cx| {
                            this.draft.manual_java = is_manual;
                            cx.notify();
                        }),
                    )
                }))
                .when(manual, |row| {
                    row.child(
                        Button::new("inst-java-browse")
                            .label(t!("versions.browse_java").to_string())
                            .on_click(cx.listener(|_, _, _, cx| {
                                let receiver = cx.prompt_for_paths(PathPromptOptions {
                                    files: true,
                                    directories: false,
                                    multiple: false,
                                    prompt: None,
                                });
                                cx.spawn(async move |weak, cx| {
                                    if let Ok(Ok(Some(paths))) = receiver.await
                                        && let Some(file) = paths.into_iter().next()
                                    {
                                        let _ = weak.update(cx, |this, cx| {
                                            this.draft.manual_java = true;
                                            this.draft.java_path = Some(file);
                                            cx.notify();
                                        });
                                    }
                                })
                                .detach();
                            })),
                    )
                }),
        )
        .when(manual, |col| {
            col.child(render_java_picker(page, javas, tokens, cx))
        })
}

fn render_java_picker(
    page: &InstancesPage,
    javas: &[JavaInstallation],
    tokens: ThemeTokens,
    cx: &mut Context<InstancesPage>,
) -> impl IntoElement {
    let selected_path = page.draft.java_path.clone();
    let path_text = selected_path
        .as_ref()
        .map(|p| p.display().to_string())
        .unwrap_or_else(|| t!("common.empty").to_string());

    div()
        .flex()
        .flex_col()
        .gap(px(8.0))
        .child(
            div()
                .text_size(px(11.5))
                .text_color(tokens.text_secondary)
                .child(path_text),
        )
        .child(div().flex().flex_row().flex_wrap().gap(px(6.0)).children(
            javas.iter().enumerate().map(|(idx, java)| {
                let path = java.executable.clone();
                let active = selected_path.as_ref() == Some(&path);
                let text = format!("Java {} ({})", java.major_version, java.raw_version);
                option_chip(("inst-java-pick", idx), text, active, tokens).on_click(cx.listener(
                    move |this, _, _, cx| {
                        this.draft.java_path = Some(path.clone());
                        cx.notify();
                    },
                ))
            }),
        ))
}

fn render_memory_and_window_block(
    page: &InstancesPage,
    cx: &mut Context<InstancesPage>,
) -> impl IntoElement {
    let tokens = SilexTheme::tokens(cx);
    let fields = [
        (t!("versions.min_memory_mb"), &page.min_mem_input),
        (t!("versions.max_memory_mb"), &page.max_mem_input),
        (t!("versions.window_width"), &page.win_w_input),
        (t!("versions.window_height"), &page.win_h_input),
    ];

    div()
        .flex()
        .flex_row()
        .gap(px(12.0))
        .children(fields.into_iter().map(|(label, input)| {
            div()
                .flex_1()
                .flex()
                .flex_col()
                .gap(px(6.0))
                .child(field_label(label.to_string(), tokens))
                .child(Input::new(input))
        }))
}

fn render_jvm_args_block(
    page: &InstancesPage,
    cx: &mut Context<InstancesPage>,
) -> impl IntoElement {
    let tokens = SilexTheme::tokens(cx);
    div()
        .flex()
        .flex_col()
        .gap(px(6.0))
        .child(field_label(
            t!("versions.custom_jvm_args").to_string(),
            tokens,
        ))
        .child(Input::new(&page.jvm_args_input))
}

fn render_actions_bar(
    inst: &InstanceRecord,
    confirm_delete: bool,
    cx: &mut Context<InstancesPage>,
) -> impl IntoElement {
    let tokens = SilexTheme::tokens(cx);
    let save_id = inst.manifest.id.clone();
    let delete_id = inst.manifest.id.clone();

    div()
        .pt(px(6.0))
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .gap(px(10.0))
        .child(
            Button::new("inst-settings-save")
                .primary()
                .label(t!("versions.save_settings").to_string())
                .on_click(cx.listener(move |this, _, _, cx| {
                    let min_raw = this.min_mem_input.read(cx).value().to_string();
                    let max_raw = this.max_mem_input.read(cx).value().to_string();
                    let w_raw = this.win_w_input.read(cx).value().to_string();
                    let h_raw = this.win_h_input.read(cx).value().to_string();
                    let jvm_raw = this.jvm_args_input.read(cx).value().to_string();
                    let java_path = this
                        .draft
                        .manual_java
                        .then(|| this.draft.java_path.clone())
                        .flatten();
                    match version_actions::parse_instance_config_form(
                        InstanceIsolationOverride::ForceIsolated,
                        java_path,
                        &min_raw,
                        &max_raw,
                        &w_raw,
                        &h_raw,
                        &jvm_raw,
                    ) {
                        Ok(cfg) => version_actions::save_instance_config(cx, save_id.clone(), cfg),
                        Err(msg) => {
                            AppState::push_toast(cx, ToastKind::Warning, msg);
                        }
                    }
                })),
        )
        .child(
            div()
                .id("inst-settings-delete")
                .h(px(LayoutTokens::CONTROL_H))
                .px(px(14.0))
                .rounded(LayoutTokens::radius_sm())
                .bg(if confirm_delete {
                    tokens.status_danger_solid
                } else {
                    tokens.status_danger_bg
                })
                .flex()
                .items_center()
                .text_size(px(12.5))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(if confirm_delete {
                    tokens.accent_fg
                } else {
                    tokens.status_danger
                })
                .cursor_pointer()
                .on_click(move |_, _, cx| {
                    if confirm_delete {
                        version_actions::delete_instance(cx, delete_id.clone());
                    } else {
                        let v = cx.global::<AppState>().instances.clone();
                        v.update(cx, |s, cx| {
                            s.confirm_delete_id = Some(delete_id.clone());
                            cx.notify();
                        });
                    }
                })
                .child(if confirm_delete {
                    t!("versions.confirm_delete").to_string()
                } else {
                    t!("versions.delete").to_string()
                }),
        )
}

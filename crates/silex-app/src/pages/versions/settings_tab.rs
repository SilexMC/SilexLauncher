//! 实例详情页「设置」标签视图（单版本隔离、Java、内存、窗口宽高、自定义 JVM 与安全删除）。

use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::Input;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Context, ElementId, FontWeight, InteractiveElement, IntoElement, ParentElement,
    PathPromptOptions, StatefulInteractiveElement, Styled, div, px,
};
use rust_i18n::t;
use silex_core::config::InstanceIsolationOverride;
use silex_core::instance::InstanceRecord;
use silex_core::java::JavaInstallation;

use crate::components::{PixelBlock, PixelBlockKind};
use crate::pages::versions::VersionsPage;
use crate::state::versions::actions as version_actions;
use crate::state::{AppState, ToastKind};
use crate::theme::{LayoutTokens, SilexTheme, ThemeTokens};

/// 渲染清爽无外框的单版本设置表单。
pub(crate) fn render_settings_tab(
    page: &VersionsPage,
    inst: &InstanceRecord,
    cx: &mut Context<VersionsPage>,
) -> impl IntoElement {
    let versions = cx.global::<AppState>().versions.read(cx);
    let javas = versions.javas.clone();
    let confirm_delete = versions.confirm_delete_id.as_deref() == Some(inst.manifest.id.as_str());

    div()
        .w_full()
        .flex()
        .flex_row()
        .items_start()
        .gap(px(24.0))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .max_w(px(680.0))
                .flex()
                .flex_col()
                .gap(px(16.0))
                .child(render_isolation_block(page, cx))
                .child(render_java_block(page, &javas, cx))
                .child(render_memory_and_window_block(page, cx))
                .child(render_jvm_args_block(page, cx))
                .child(render_actions_bar(inst, confirm_delete, cx)),
        )
        .child(render_icon_preview(
            &inst.manifest.id,
            &inst.manifest.name,
            cx,
        ))
}

fn render_icon_preview(id: &str, name: &str, cx: &mut Context<VersionsPage>) -> impl IntoElement {
    let tokens = SilexTheme::tokens(cx);
    div()
        .flex_shrink_0()
        .flex()
        .flex_col()
        .items_center()
        .gap(px(8.0))
        .child(
            div()
                .size(px(108.0))
                .rounded(LayoutTokens::radius_card())
                .bg(tokens.surface_card)
                .border_1()
                .border_color(tokens.border_card)
                .shadow(tokens.shadow_card())
                .flex()
                .items_center()
                .justify_center()
                .child(PixelBlock::new(PixelBlockKind::from_seed(id), 68.0).rounded(px(12.0))),
        )
        .child(
            div()
                .max_w(px(120.0))
                .overflow_hidden()
                .text_size(px(11.5))
                .text_color(tokens.text_muted)
                .child(name.to_owned()),
        )
}

fn field_label(text: impl Into<String>, tokens: ThemeTokens) -> gpui_kit::Div {
    div()
        .text_size(px(12.5))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(tokens.text_strong)
        .child(text.into())
}

fn render_jvm_args_block(page: &VersionsPage, cx: &mut Context<VersionsPage>) -> impl IntoElement {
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
    cx: &mut Context<VersionsPage>,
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
                        this.draft.isolation,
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
                        let v = cx.global::<AppState>().versions.clone();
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

fn option_chip(
    id: impl Into<ElementId>,
    label: String,
    active: bool,
    tokens: ThemeTokens,
) -> gpui_kit::Stateful<gpui_kit::Div> {
    div()
        .id(id)
        .h(px(LayoutTokens::CONTROL_H))
        .px(px(12.0))
        .rounded(LayoutTokens::radius_sm())
        .bg(if active {
            tokens.accent_soft
        } else {
            tokens.surface_card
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
            FontWeight::MEDIUM
        })
        .text_color(if active {
            tokens.accent
        } else {
            tokens.text_primary
        })
        .cursor_pointer()
        .child(label)
}

fn render_isolation_block(page: &VersionsPage, cx: &mut Context<VersionsPage>) -> impl IntoElement {
    let tokens = SilexTheme::tokens(cx);
    let cur = page.draft.isolation;
    let options = [
        (
            InstanceIsolationOverride::Inherit,
            t!("versions.isolation_inherit"),
        ),
        (
            InstanceIsolationOverride::ForceIsolated,
            t!("versions.isolation_isolated"),
        ),
        (
            InstanceIsolationOverride::ForceShared,
            t!("versions.isolation_shared"),
        ),
    ];

    div()
        .flex()
        .flex_col()
        .gap(px(6.0))
        .child(field_label(t!("versions.isolation").to_string(), tokens))
        .child(
            div()
                .flex()
                .flex_row()
                .gap(px(8.0))
                .children(options.into_iter().enumerate().map(|(idx, (opt, label))| {
                    option_chip(("inst-iso-opt", idx), label.to_string(), cur == opt, tokens)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.draft.isolation = opt;
                            cx.notify();
                        }))
                })),
        )
}

fn render_java_block(
    page: &VersionsPage,
    javas: &[JavaInstallation],
    cx: &mut Context<VersionsPage>,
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
    page: &VersionsPage,
    javas: &[JavaInstallation],
    tokens: ThemeTokens,
    cx: &mut Context<VersionsPage>,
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
    page: &VersionsPage,
    cx: &mut Context<VersionsPage>,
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

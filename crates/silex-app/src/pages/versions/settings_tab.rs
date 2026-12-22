//! 实例详情页「设置」标签视图（单版本隔离、Java、内存、窗口宽高、自定义 JVM 与安全删除）。

use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::Input;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Context, FontWeight, InteractiveElement, IntoElement, ParentElement, PathPromptOptions,
    StatefulInteractiveElement, Styled, div, px,
};
use rust_i18n::t;
use silex_core::config::InstanceIsolationOverride;
use silex_core::instance::InstanceSummary;
use silex_core::java::JavaInstallation;

use crate::pages::versions::VersionsPage;
use crate::state::versions::actions as version_actions;
use crate::state::{AppState, ToastKind};
use crate::theme::{LayoutTokens, SilexTheme};

/// 渲染清爽无外框的单版本设置表单。
pub(crate) fn render_settings_tab(
    page: &VersionsPage,
    inst: &InstanceSummary,
    cx: &mut Context<VersionsPage>,
) -> impl IntoElement {
    let tokens = SilexTheme::tokens(cx);
    let versions = cx.global::<AppState>().versions.read(cx);
    let javas = versions.javas.clone();
    let confirm_delete = versions.confirm_delete_id.as_deref() == Some(inst.id.as_str());
    let version_dir = inst.version_dir.clone();
    let delete_id = inst.id.clone();

    div()
        .max_w(px(680.0))
        .flex()
        .flex_col()
        .gap(px(16.0))
        .child(render_isolation_block(page, cx))
        .child(render_java_block(page, &javas, cx))
        .child(render_memory_and_window_block(page, cx))
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(6.0))
                .child(
                    div()
                        .text_size(px(12.5))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(tokens.text_strong)
                        .child(t!("versions.custom_jvm_args").to_string()),
                )
                .child(Input::new(&page.jvm_args_input)),
        )
        .child(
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
                            let java_path = if this.draft.manual_java {
                                this.draft.java_path.clone()
                            } else {
                                None
                            };
                            match version_actions::parse_instance_config_form(
                                this.draft.isolation,
                                java_path,
                                &min_raw,
                                &max_raw,
                                &w_raw,
                                &h_raw,
                                &jvm_raw,
                            ) {
                                Ok(cfg) => {
                                    version_actions::save_instance_config(
                                        cx,
                                        version_dir.clone(),
                                        cfg,
                                    );
                                }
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
                ),
        )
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
        .child(
            div()
                .text_size(px(12.5))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(tokens.text_strong)
                .child(t!("versions.isolation").to_string()),
        )
        .child(
            div()
                .flex()
                .flex_row()
                .gap(px(8.0))
                .children(options.into_iter().enumerate().map(|(idx, (opt, label))| {
                    let active = cur == opt;
                    div()
                        .id(("inst-iso-opt", idx))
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
                        .text_color(if active {
                            tokens.accent
                        } else {
                            tokens.text_primary
                        })
                        .cursor_pointer()
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.draft.isolation = opt;
                            cx.notify();
                        }))
                        .child(label.to_string())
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
    let selected_path = page.draft.java_path.clone();

    div()
        .flex()
        .flex_col()
        .gap(px(8.0))
        .child(
            div()
                .text_size(px(12.5))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(tokens.text_strong)
                .child(t!("versions.java").to_string()),
        )
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(8.0))
                .child(
                    Button::new("inst-java-global")
                        .label(t!("versions.java_follow_global").to_string())
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.draft.manual_java = false;
                            cx.notify();
                        })),
                )
                .child(
                    Button::new("inst-java-manual")
                        .label(t!("versions.java_manual").to_string())
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.draft.manual_java = true;
                            cx.notify();
                        })),
                )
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
            col.child(
                div()
                    .text_size(px(11.5))
                    .text_color(tokens.text_secondary)
                    .child(
                        selected_path
                            .as_ref()
                            .map(|p| p.display().to_string())
                            .unwrap_or_else(|| t!("common.empty").to_string()),
                    ),
            )
            .child(div().flex().flex_row().flex_wrap().gap(px(6.0)).children(
                javas.iter().enumerate().map(|(idx, java)| {
                    let path = java.executable.clone();
                    let active = selected_path.as_ref() == Some(&path);
                    div()
                        .id(("inst-java-pick", idx))
                        .px(px(10.0))
                        .py(px(6.0))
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
                        .text_size(px(11.5))
                        .text_color(if active {
                            tokens.accent
                        } else {
                            tokens.text_primary
                        })
                        .cursor_pointer()
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.draft.java_path = Some(path.clone());
                            cx.notify();
                        }))
                        .child(format!(
                            "Java {} ({})",
                            java.major_version, java.raw_version
                        ))
                }),
            ))
        })
}

fn render_memory_and_window_block(
    page: &VersionsPage,
    cx: &mut Context<VersionsPage>,
) -> impl IntoElement {
    let tokens = SilexTheme::tokens(cx);
    let field = |label: String,
                 input: &gpui_kit::Entity<gpui_kit::component::input::InputState>| {
        div()
            .flex_1()
            .flex()
            .flex_col()
            .gap(px(6.0))
            .child(
                div()
                    .text_size(px(12.5))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(tokens.text_strong)
                    .child(label),
            )
            .child(Input::new(input))
    };

    div()
        .flex()
        .flex_row()
        .gap(px(12.0))
        .child(field(
            t!("versions.min_memory_mb").to_string(),
            &page.min_mem_input,
        ))
        .child(field(
            t!("versions.max_memory_mb").to_string(),
            &page.max_mem_input,
        ))
        .child(field(
            t!("versions.window_width").to_string(),
            &page.win_w_input,
        ))
        .child(field(
            t!("versions.window_height").to_string(),
            &page.win_h_input,
        ))
}

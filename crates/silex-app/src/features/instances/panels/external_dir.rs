//! 外部 `.minecraft` / PCL / HMCL / MultiMC / Prism / Modrinth 目录极简导入视图（自动探测 + 全量迁入）。

use std::path::PathBuf;

use gpui_kit::assets::IconName;
use gpui_kit::component::Disableable as _;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::Input;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyWindowHandle, Context, FontWeight, InteractiveElement, IntoElement, ParentElement,
    PathPromptOptions, StatefulInteractiveElement, Styled, div, px,
};
use rust_i18n::t;
use silex_content::store::{ExternalDirProbe, ExternalVersionCandidate, probe_external_directory};

use crate::app::{AppState, ToastKind};
use crate::features::instances::core::helpers::{
    build_external_import_request, format_external_probe_summary, infer_dir_display_name,
};
use crate::features::instances::panels::import_panel::render_picker_button;
use crate::features::instances::{ExternalDirProbeState, InstancesPage};
use crate::infra::runtime::TokioRuntime;
use crate::ui::theme::{LayoutTokens, SilexTheme, ThemeTokens};

/// 渲染外部游戏目录极简导入表单（选目录自动探测 + 可选多版本切换 + 可选实例名 + 全量迁入）。
pub(super) fn render_external_dir_form(
    page: &InstancesPage,
    importing: bool,
    cx: &mut Context<InstancesPage>,
) -> impl IntoElement {
    let tokens = SilexTheme::tokens(cx);
    let selected_dir = page
        .import_panel
        .draft
        .source_path
        .as_deref()
        .map(infer_dir_display_name);
    let probe = &page.import_panel.draft.probe;
    let submit_disabled = importing
        || matches!(
            probe,
            ExternalDirProbeState::Probing
                | ExternalDirProbeState::Unrecognized
                | ExternalDirProbeState::Error(_)
        );

    div()
        .flex_1()
        .flex()
        .flex_col()
        .justify_between()
        .gap(px(14.0))
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(10.0))
                .child(
                    render_picker_button(
                        "inst-import-browse-dir",
                        t!("versions.import_pick_dir").to_string(),
                        selected_dir,
                        tokens,
                    )
                    .on_click(cx.listener(|_, _, window, cx| {
                        let receiver = cx.prompt_for_paths(PathPromptOptions {
                            files: false,
                            directories: true,
                            multiple: false,
                            prompt: None,
                        });
                        let window_handle = window.window_handle();
                        cx.spawn(async move |weak, cx| {
                            if let Ok(Ok(Some(paths))) = receiver.await
                                && let Some(dir) = paths.into_iter().next()
                            {
                                drop(weak.update(cx, |this, cx| {
                                    start_directory_probe(this, dir, window_handle, cx);
                                }));
                            }
                        })
                        .detach();
                    })),
                )
                .when_some(render_probe_section(probe, tokens, cx), |el, section| {
                    el.child(section)
                })
                .child(Input::new(&page.import_panel.name_input)),
        )
        .child(
            Button::new("inst-import-dir-submit")
                .w_full()
                .h(px(36.0))
                .primary()
                .disabled(submit_disabled)
                .icon(IconName::Upload)
                .label(if importing {
                    t!("versions.importing").to_string()
                } else {
                    t!("versions.import_external_action").to_string()
                })
                .on_click(cx.listener(|this, _, window, cx| {
                    if this.import_panel.draft.source_path.is_none() {
                        AppState::push_toast(
                            cx,
                            ToastKind::Warning,
                            t!("versions.import_dir_required").to_string(),
                        );
                        return;
                    }
                    let Some((layout, candidate)) = this.import_panel.draft.probe.selected_target()
                    else {
                        AppState::push_toast(
                            cx,
                            ToastKind::Warning,
                            t!("versions.import_unrecognized_dir").to_string(),
                        );
                        return;
                    };

                    let raw_name = this.import_panel.name_input.read(cx).value().to_string();
                    let req = build_external_import_request(layout, candidate, &raw_name);

                    this.import_panel.draft.open = false;
                    this.import_panel.draft.source_path = None;
                    this.import_panel.draft.probe = ExternalDirProbeState::Idle;
                    this.import_panel.probe_task = None;
                    this.import_panel
                        .name_input
                        .update(cx, |s, cx| s.set_value("", window, cx));
                    cx.notify();

                    AppState::import_external_dir(cx, req);
                })),
        )
}

/// 在后台线程池异步只读探测外部游戏目录，并将监听任务保存在面板实体内（新选目录自动取消旧探测）。
fn start_directory_probe(
    page: &mut InstancesPage,
    dir: PathBuf,
    window_handle: AnyWindowHandle,
    cx: &mut Context<InstancesPage>,
) {
    page.import_panel.draft.source_path = Some(dir.clone());
    page.import_panel.draft.probe = ExternalDirProbeState::Probing;
    cx.notify();

    let dir_for_bg = dir.clone();
    let Some(bg_task) = TokioRuntime::spawn(cx, async move {
        tokio::task::spawn_blocking(move || probe_external_directory(&dir_for_bg)).await
    }) else {
        page.import_panel.draft.probe =
            ExternalDirProbeState::Error(t!("errors.runtime_unavailable").to_string());
        cx.notify();
        return;
    };

    page.import_panel.probe_task = Some(cx.spawn(async move |weak, cx| {
        let outcome = bg_task.await;
        drop(window_handle.update(cx, |_, window, cx| {
            drop(weak.update(cx, |this, cx| {
                // 仅当用户当前选中的目录仍为本次探测目录时回填结果，避免乱序覆盖
                if this.import_panel.draft.source_path.as_deref() != Some(dir.as_path()) {
                    return;
                }
                match outcome {
                    Ok(Ok(Ok(ExternalDirProbe::Single { layout, candidate }))) => {
                        let suggested = candidate.suggested_name.clone();
                        this.import_panel.draft.probe =
                            ExternalDirProbeState::Ready { layout, candidate };
                        this.import_panel.name_input.update(cx, |s, cx| {
                            s.set_value(suggested, window, cx);
                        });
                    }
                    Ok(Ok(Ok(ExternalDirProbe::MultipleVersions { layout, candidates }))) => {
                        let suggested = candidates
                            .first()
                            .map(|c| c.suggested_name.clone())
                            .unwrap_or_default();
                        this.import_panel.draft.probe = ExternalDirProbeState::MultiVersion {
                            layout,
                            candidates,
                            selected_index: 0,
                        };
                        this.import_panel.name_input.update(cx, |s, cx| {
                            s.set_value(suggested, window, cx);
                        });
                    }
                    Ok(Ok(Ok(ExternalDirProbe::Unrecognized))) => {
                        this.import_panel.draft.probe = ExternalDirProbeState::Unrecognized;
                    }
                    Ok(Ok(Err(err))) => {
                        this.import_panel.draft.probe =
                            ExternalDirProbeState::Error(err.to_string());
                    }
                    Ok(Err(err)) => {
                        this.import_panel.draft.probe =
                            ExternalDirProbeState::Error(err.to_string());
                    }
                    Err(err) => {
                        this.import_panel.draft.probe =
                            ExternalDirProbeState::Error(err.to_string());
                    }
                }
                cx.notify();
            }));
        }));
    }));
}

/// 根据当前异步探测状态渲染紧凑摘要、多版本选择器或错误提示（`Idle` 返回 `None`）。
fn render_probe_section(
    probe: &ExternalDirProbeState,
    tokens: ThemeTokens,
    cx: &mut Context<InstancesPage>,
) -> Option<gpui_kit::AnyElement> {
    match probe {
        ExternalDirProbeState::Idle => None,
        ExternalDirProbeState::Probing => Some(
            div()
                .px(px(2.0))
                .text_size(px(11.5))
                .text_color(tokens.text_muted)
                .child(t!("versions.import_probing").to_string())
                .into_any_element(),
        ),
        ExternalDirProbeState::Ready { candidate, .. } => {
            let summary = format_external_probe_summary(&candidate.mc_version, &candidate.loader);
            Some(
                div()
                    .w_full()
                    .px(px(10.0))
                    .py(px(6.0))
                    .rounded(LayoutTokens::radius_sm())
                    .bg(tokens.surface_item)
                    .border_1()
                    .border_color(tokens.border_subtle)
                    .text_size(px(11.5))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(tokens.text_secondary)
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .child(summary)
                    .into_any_element(),
            )
        }
        ExternalDirProbeState::MultiVersion {
            candidates,
            selected_index,
            ..
        } => Some(
            render_multi_version_picker(candidates, *selected_index, tokens, cx).into_any_element(),
        ),
        ExternalDirProbeState::Unrecognized => Some(
            div()
                .w_full()
                .px(px(10.0))
                .py(px(7.0))
                .rounded(LayoutTokens::radius_sm())
                .bg(tokens.status_warning_bg)
                .border_1()
                .border_color(tokens.status_warning)
                .text_size(px(11.5))
                .text_color(tokens.status_warning)
                .child(t!("versions.import_unrecognized_dir").to_string())
                .into_any_element(),
        ),
        ExternalDirProbeState::Error(msg) => Some(
            div()
                .w_full()
                .px(px(10.0))
                .py(px(7.0))
                .rounded(LayoutTokens::radius_sm())
                .bg(tokens.status_danger_bg)
                .border_1()
                .border_color(tokens.status_danger)
                .text_size(px(11.5))
                .text_color(tokens.status_danger)
                .child(msg.clone())
                .into_any_element(),
        ),
    }
}

/// 渲染标准 `.minecraft` 多版本紧凑选择器（适配 `248px` 极简菜单宽度）。
fn render_multi_version_picker(
    candidates: &[ExternalVersionCandidate],
    selected_index: usize,
    tokens: ThemeTokens,
    cx: &mut Context<InstancesPage>,
) -> impl IntoElement {
    div()
        .flex()
        .flex_col()
        .gap(px(4.0))
        .child(
            div()
                .px(px(2.0))
                .text_size(px(11.0))
                .font_weight(FontWeight::MEDIUM)
                .text_color(tokens.text_muted)
                .child(t!("versions.import_pick_version").to_string()),
        )
        .child(
            div()
                .id("inst-import-version-list")
                .w_full()
                .max_h(px(124.0))
                .overflow_y_scroll()
                .p(px(3.0))
                .rounded(LayoutTokens::radius_sm())
                .bg(tokens.surface_item)
                .border_1()
                .border_color(tokens.border_subtle)
                .flex()
                .flex_col()
                .gap(px(2.0))
                .children(candidates.iter().enumerate().map(|(idx, cand)| {
                    let active = idx == selected_index;
                    let summary = format_external_probe_summary(&cand.mc_version, &cand.loader);
                    let title = cand.id.clone();

                    div()
                        .id(("inst-import-ver-opt", idx))
                        .w_full()
                        .px(px(8.0))
                        .py(px(5.0))
                        .rounded(px(5.0))
                        .bg(if active {
                            tokens.accent_soft
                        } else {
                            gpui_kit::Hsla::transparent_black()
                        })
                        .border_1()
                        .border_color(if active {
                            tokens.accent
                        } else {
                            gpui_kit::Hsla::transparent_black()
                        })
                        .flex()
                        .flex_col()
                        .gap(px(1.0))
                        .cursor_pointer()
                        .hover(move |s| {
                            if active {
                                s
                            } else {
                                s.bg(tokens.surface_item_hover)
                            }
                        })
                        .on_click(cx.listener(move |this, _, window, cx| {
                            if let ExternalDirProbeState::MultiVersion {
                                candidates,
                                selected_index,
                                ..
                            } = &mut this.import_panel.draft.probe
                                && *selected_index != idx
                                && let Some(next_cand) = candidates.get(idx)
                            {
                                let prev_suggested = candidates
                                    .get(*selected_index)
                                    .map(|c| c.suggested_name.as_str());
                                let cur_input =
                                    this.import_panel.name_input.read(cx).value().to_string();
                                let should_sync_name = cur_input.trim().is_empty()
                                    || prev_suggested.is_some_and(|p| p == cur_input.trim());
                                let next_name = next_cand.suggested_name.clone();
                                *selected_index = idx;
                                if should_sync_name {
                                    this.import_panel.name_input.update(cx, |s, cx| {
                                        s.set_value(next_name, window, cx);
                                    });
                                }
                                cx.notify();
                            }
                        }))
                        .child(
                            div()
                                .text_size(px(12.0))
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
                                .overflow_hidden()
                                .whitespace_nowrap()
                                .child(title),
                        )
                        .child(
                            div()
                                .text_size(px(10.5))
                                .text_color(tokens.text_muted)
                                .overflow_hidden()
                                .whitespace_nowrap()
                                .child(summary),
                        )
                })),
        )
}

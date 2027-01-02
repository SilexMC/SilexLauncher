//! 外部实例导入极简浮出菜单（支持 `.mrpack` 整合包与外部游戏目录）。

use super::external_dir;

use gpui_kit::assets::IconName;
use gpui_kit::component::Icon;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::Input;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Context, ElementId, FontWeight, InteractiveElement, IntoElement, MouseButton, ParentElement,
    PathPromptOptions, StatefulInteractiveElement, Styled, div, px,
};
use rust_i18n::t;

use crate::app::{AppState, ToastKind};
use crate::features::instances::{ExternalDirProbeState, ImportMode, InstancesPage};
use crate::ui::theme::{LayoutTokens, SilexTheme, ThemeTokens};

/// 渲染「导入实例」按钮正下方浮出的极简竖向小菜单（支持展开与收起双向弹性动画）。
pub(crate) fn render_import_popover(
    page: &InstancesPage,
    is_open: bool,
    progress: f32,
    cx: &mut Context<InstancesPage>,
) -> impl IntoElement {
    let tokens = SilexTheme::tokens(cx);
    let mode = page.import_panel.draft.mode;
    let importing = crate::features::instances::InstanceStoreGlobal::entity(cx)
        .read(cx)
        .importing_external;
    let slide_y = px(-10.0 * (1.0 - progress));

    div()
        .id("inst-import-popover-backdrop")
        .absolute()
        .top(px(100.0))
        .left_0()
        .right_0()
        .bottom_0()
        .when(is_open, |el| {
            el.occlude()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _, _, cx| {
                        cx.stop_propagation();
                        this.import_panel.draft.open = false;
                        cx.notify();
                    }),
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    cx.stop_propagation();
                    this.import_panel.draft.open = false;
                    cx.notify();
                }))
        })
        .child(
            div()
                .id("inst-import-popover-card")
                .absolute()
                .top(px(12.0) + slide_y)
                .right(px(64.0))
                .w(px(248.0))
                .min_h(px(256.0))
                .px(px(16.0))
                .py(px(18.0))
                .opacity(progress)
                .rounded(LayoutTokens::radius_card())
                .bg(tokens.surface_modal)
                .border_1()
                .border_color(tokens.border_strong)
                .shadow(tokens.shadow_popover())
                .flex()
                .flex_col()
                .gap(px(16.0))
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(|_, _, cx| cx.stop_propagation())
                .on_scroll(|_, _, cx| cx.stop_propagation())
                .child(
                    div()
                        .w_full()
                        .p(px(3.0))
                        .rounded(LayoutTokens::radius_sm())
                        .bg(tokens.surface_item)
                        .border_1()
                        .border_color(tokens.border_subtle)
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(3.0))
                        .child(
                            mode_segment_tab(
                                "inst-import-mode-mrpack",
                                t!("versions.import_mode_mrpack").to_string(),
                                mode == ImportMode::Mrpack,
                                tokens,
                            )
                            .on_click(cx.listener(|this, _, _, cx| {
                                if this.import_panel.draft.mode != ImportMode::Mrpack {
                                    this.import_panel.draft.mode = ImportMode::Mrpack;
                                    this.import_panel.draft.source_path = None;
                                    this.import_panel.draft.probe = ExternalDirProbeState::Idle;
                                    this.import_panel.probe_task = None;
                                    cx.notify();
                                }
                            })),
                        )
                        .child(
                            mode_segment_tab(
                                "inst-import-mode-dir",
                                t!("versions.import_mode_dir").to_string(),
                                mode == ImportMode::ExternalDir,
                                tokens,
                            )
                            .on_click(cx.listener(|this, _, _, cx| {
                                if this.import_panel.draft.mode != ImportMode::ExternalDir {
                                    this.import_panel.draft.mode = ImportMode::ExternalDir;
                                    this.import_panel.draft.source_path = None;
                                    this.import_panel.draft.probe = ExternalDirProbeState::Idle;
                                    this.import_panel.probe_task = None;
                                    cx.notify();
                                }
                            })),
                        ),
                )
                .child(match mode {
                    ImportMode::Mrpack => render_mrpack_form(page, cx).into_any_element(),
                    ImportMode::ExternalDir => {
                        external_dir::render_external_dir_form(page, importing, cx)
                            .into_any_element()
                    }
                }),
        )
}

fn mode_segment_tab(
    id: impl Into<ElementId>,
    label: String,
    active: bool,
    tokens: ThemeTokens,
) -> gpui_kit::Stateful<gpui_kit::Div> {
    div()
        .id(id)
        .flex_1()
        .h(px(28.0))
        .px(px(6.0))
        .rounded(px(6.0))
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
        .items_center()
        .justify_center()
        .text_size(px(12.0))
        .font_weight(if active {
            FontWeight::SEMIBOLD
        } else {
            FontWeight::MEDIUM
        })
        .text_color(if active {
            tokens.accent
        } else {
            tokens.text_secondary
        })
        .cursor_pointer()
        .child(label)
}

/// 极简全宽路径选择按钮：未选时显示动作提示，已选时直接展示文件名或目录名。
pub(super) fn render_picker_button(
    id: impl Into<ElementId>,
    placeholder: String,
    selected_label: Option<String>,
    tokens: ThemeTokens,
) -> gpui_kit::Stateful<gpui_kit::Div> {
    let has_selected = selected_label.is_some();
    let display = selected_label.unwrap_or(placeholder);

    div()
        .id(id)
        .w_full()
        .h(px(40.0))
        .px(px(12.0))
        .rounded(LayoutTokens::radius_sm())
        .bg(if has_selected {
            tokens.accent_soft
        } else {
            tokens.surface_item
        })
        .border_1()
        .border_color(if has_selected {
            tokens.accent
        } else {
            tokens.border_card
        })
        .flex()
        .flex_row()
        .items_center()
        .gap(px(8.0))
        .cursor_pointer()
        .hover(move |s| {
            s.bg(if has_selected {
                tokens.accent_soft
            } else {
                tokens.surface_item_hover
            })
            .border_color(if has_selected {
                tokens.accent
            } else {
                tokens.border_strong
            })
        })
        .child(
            Icon::new(IconName::FolderOpen)
                .size(px(14.0))
                .text_color(if has_selected {
                    tokens.accent
                } else {
                    tokens.text_muted
                }),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .text_size(px(12.5))
                .font_weight(if has_selected {
                    FontWeight::SEMIBOLD
                } else {
                    FontWeight::MEDIUM
                })
                .text_color(if has_selected {
                    tokens.text_strong
                } else {
                    tokens.text_primary
                })
                .overflow_hidden()
                .whitespace_nowrap()
                .child(display),
        )
}

fn render_mrpack_form(page: &InstancesPage, cx: &mut Context<InstancesPage>) -> impl IntoElement {
    let tokens = SilexTheme::tokens(cx);
    let selected_file = page
        .import_panel
        .draft
        .source_path
        .as_ref()
        .and_then(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()));

    div()
        .flex_1()
        .flex()
        .flex_col()
        .justify_between()
        .gap(px(16.0))
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(12.0))
                .child(
                    render_picker_button(
                        "inst-import-browse-mrpack",
                        t!("versions.import_pick_mrpack").to_string(),
                        selected_file,
                        tokens,
                    )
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
                                drop(weak.update(cx, |this, cx| {
                                    this.import_panel.draft.source_path = Some(file);
                                    cx.notify();
                                }));
                            }
                        })
                        .detach();
                    })),
                )
                .child(Input::new(&page.import_panel.name_input)),
        )
        .child(
            Button::new("inst-import-mrpack-submit")
                .w_full()
                .h(px(36.0))
                .primary()
                .icon(IconName::Upload)
                .label(t!("versions.import_mrpack_action").to_string())
                .on_click(cx.listener(|this, _, _, cx| {
                    let Some(path_ref) = this.import_panel.draft.source_path.as_deref() else {
                        AppState::push_toast(
                            cx,
                            ToastKind::Warning,
                            t!("versions.import_file_required").to_string(),
                        );
                        return;
                    };
                    let is_supported_pack = path_ref
                        .extension()
                        .and_then(|e| e.to_str())
                        .is_some_and(|e| {
                            e.eq_ignore_ascii_case("mrpack") || e.eq_ignore_ascii_case("zip")
                        });
                    if !is_supported_pack {
                        AppState::push_toast(
                            cx,
                            ToastKind::Warning,
                            t!("versions.import_mrpack_invalid_ext").to_string(),
                        );
                        return;
                    }
                    let raw_name = this.import_panel.name_input.read(cx).value();
                    let opt_name = Some(raw_name.trim().to_owned()).filter(|s| !s.is_empty());
                    if let Some(path) = this.import_panel.draft.source_path.take() {
                        AppState::import_mrpack(cx, path, opt_name);
                    }
                    this.import_panel.draft.open = false;
                    cx.notify();
                })),
        )
}

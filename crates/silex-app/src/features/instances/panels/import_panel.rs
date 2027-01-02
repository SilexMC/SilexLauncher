//! 外部实例导入浮出菜单（支持 `.mrpack` 整合包与 `.minecraft` / PCL / HMCL 目录）。

use super::external_dir;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::Input;
use gpui_kit::{
    Context, ElementId, FontWeight, InteractiveElement, IntoElement, MouseButton, ParentElement,
    PathPromptOptions, StatefulInteractiveElement, Styled, Window, div, px,
};
use rust_i18n::t;

use crate::app::{AppState, ToastKind};
use crate::features::instances::{ImportMode, InstancesPage};
use crate::ui::theme::{LayoutTokens, SilexTheme, ThemeTokens};
use crate::ui::widgets::motion::{EntranceMotion, keyed_entrance};

/// 渲染「导入实例」按钮正下方浮出的竖向小菜单。
pub(crate) fn render_import_popover(
    page: &InstancesPage,
    window: &mut Window,
    cx: &mut Context<InstancesPage>,
) -> impl IntoElement {
    let tokens = SilexTheme::tokens(cx);
    let mode = page.import_panel.draft.mode;
    let importing = crate::features::instances::InstanceStoreGlobal::entity(cx)
        .read(cx)
        .importing_external;
    let (pop_opacity, pop_offset_y) = keyed_entrance(
        "inst-import-popover-motion",
        page.import_panel.draft.open,
        EntranceMotion::new(4.0, 140),
        window,
        cx,
    );

    div()
        .id("inst-import-popover-backdrop")
        .absolute()
        .top(px(100.0))
        .left_0()
        .right_0()
        .bottom_0()
        .occlude()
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
        .child(
            div()
                .id("inst-import-popover-card")
                .absolute()
                .top(px(4.0) + pop_offset_y)
                .right(px(28.0))
                .w(px(340.0))
                .max_h(px(430.0))
                .p(px(16.0))
                .opacity(pop_opacity)
                .rounded(LayoutTokens::radius_card())
                .bg(tokens.surface_modal)
                .border_1()
                .border_color(tokens.border_strong)
                .shadow(tokens.shadow_popover())
                .overflow_y_scroll()
                .flex()
                .flex_col()
                .gap(px(14.0))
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
                        .gap(px(4.0))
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
        .h(px(30.0))
        .px(px(10.0))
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
        .text_size(px(12.5))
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

fn render_mrpack_form(page: &InstancesPage, cx: &mut Context<InstancesPage>) -> impl IntoElement {
    let tokens = SilexTheme::tokens(cx);
    let path_display = page
        .import_panel
        .draft
        .source_path
        .as_ref()
        .and_then(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()))
        .unwrap_or_else(|| t!("versions.import_no_file").to_string());

    div()
        .flex()
        .flex_col()
        .gap(px(12.0))
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(10.0))
                .child(
                    Button::new("inst-import-browse-mrpack")
                        .icon(IconName::FolderOpen)
                        .label(t!("versions.import_pick_mrpack").to_string())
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
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_size(px(12.0))
                        .text_color(tokens.text_secondary)
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .child(path_display),
                ),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(6.0))
                .child(form_label(
                    t!("versions.import_name_optional").to_string(),
                    tokens,
                ))
                .child(Input::new(&page.import_panel.name_input)),
        )
        .child(
            Button::new("inst-import-mrpack-submit")
                .w_full()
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

/// 导入面板共用字段标题。
pub(super) fn form_label(text: String, tokens: ThemeTokens) -> gpui_kit::Div {
    div()
        .text_size(px(12.0))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(tokens.text_strong)
        .child(text)
}

/// 导入面板共用选项胶囊。
pub(super) fn mode_chip(
    id: impl Into<ElementId>,
    label: String,
    active: bool,
    tokens: ThemeTokens,
) -> gpui_kit::Stateful<gpui_kit::Div> {
    div()
        .id(id)
        .h(px(32.0))
        .px(px(12.0))
        .rounded(LayoutTokens::radius_sm())
        .bg(if active {
            tokens.accent_soft
        } else {
            tokens.surface_item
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

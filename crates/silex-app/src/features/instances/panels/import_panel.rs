//! 外部实例导入面板（支持 `.mrpack` 整合包与 `.minecraft` / PCL / HMCL 目录）。

use super::external_dir;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::Input;
use gpui_kit::{
    Context, ElementId, FontWeight, InteractiveElement, IntoElement, ParentElement,
    PathPromptOptions, StatefulInteractiveElement, Styled, div, px,
};
use rust_i18n::t;

use crate::app::{AppState, ToastKind};
use crate::features::instances::{ImportMode, InstancesPage};
use crate::ui::theme::{LayoutTokens, SilexTheme, ThemeTokens};
use crate::ui::widgets::{InlineHint, SectionCard, Tone};

/// 渲染可展开的外部实例导入表单卡片。
pub(crate) fn render_import_panel(
    page: &InstancesPage,
    cx: &mut Context<InstancesPage>,
) -> impl IntoElement {
    let tokens = SilexTheme::tokens(cx);
    let mode = page.import_panel.draft.mode;
    let importing = crate::features::instances::InstanceStoreGlobal::entity(cx)
        .read(cx)
        .importing_external;

    SectionCard::new()
        .title(t!("versions.import_title").to_string())
        .subtitle(t!("versions.import_subtitle").to_string())
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .gap(px(10.0))
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(8.0))
                        .child(
                            mode_chip(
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
                            mode_chip(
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
                .child(
                    Button::new("inst-import-close")
                        .icon(IconName::Close)
                        .label(t!("versions.import_close").to_string())
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.import_panel.draft.open = false;
                            cx.notify();
                        })),
                ),
        )
        .child(match mode {
            ImportMode::Mrpack => render_mrpack_form(page, cx).into_any_element(),
            ImportMode::ExternalDir => {
                external_dir::render_external_dir_form(page, importing, cx).into_any_element()
            }
        })
}

fn render_mrpack_form(page: &InstancesPage, cx: &mut Context<InstancesPage>) -> impl IntoElement {
    let tokens = SilexTheme::tokens(cx);
    let path_display = page
        .import_panel
        .draft
        .source_path
        .as_ref()
        .map(|p| p.display().to_string())
        .unwrap_or_else(|| t!("versions.import_no_file").to_string());

    div()
        .flex()
        .flex_col()
        .gap(px(12.0))
        .child(InlineHint::new(
            Tone::Info,
            t!("versions.import_mrpack_hint").to_string(),
        ))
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
            div().flex().flex_row().justify_end().child(
                Button::new("inst-import-mrpack-submit")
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
            ),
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

//! 外部 `.minecraft` / PCL / HMCL 目录导入表单视图。

use gpui_kit::assets::IconName;
use gpui_kit::component::Disableable as _;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::Input;
use gpui_kit::component::switch::Switch;
use gpui_kit::{
    Context, IntoElement, ParentElement, PathPromptOptions, StatefulInteractiveElement, Styled,
    div, px,
};
use rust_i18n::t;
use silex_core::instance::LoaderKind;

use crate::app::{AppState, ToastKind};
use crate::features::instances::InstancesPage;
use crate::features::instances::core::helpers::{
    infer_dir_display_name, validate_external_import_form,
};
use crate::features::instances::core::transfer as version_transfer;
use crate::features::instances::panels::import_panel::{form_label, mode_chip};
use crate::ui::theme::{SilexTheme, ThemeTokens};
use crate::ui::widgets::{InlineHint, Tone};

/// 渲染外部游戏目录导入表单。
pub(super) fn render_external_dir_form(
    page: &InstancesPage,
    importing: bool,
    cx: &mut Context<InstancesPage>,
) -> impl IntoElement {
    let tokens = SilexTheme::tokens(cx);
    let path_display = page
        .import_panel
        .draft
        .source_path
        .as_ref()
        .map(|p| p.display().to_string())
        .unwrap_or_else(|| t!("versions.import_no_dir").to_string());
    let cur_loader = page.import_panel.draft.loader_kind;
    let include_saves = page.import_panel.draft.include_saves;
    let loaders = [
        (
            "inst-imp-ld-vanilla",
            LoaderKind::Vanilla,
            t!("versions.loader_vanilla"),
        ),
        ("inst-imp-ld-fabric", LoaderKind::Fabric, "Fabric".into()),
        (
            "inst-imp-ld-neoforge",
            LoaderKind::NeoForge,
            "NeoForge".into(),
        ),
        ("inst-imp-ld-forge", LoaderKind::Forge, "Forge".into()),
    ];

    div()
        .flex()
        .flex_col()
        .gap(px(12.0))
        .child(InlineHint::new(
            Tone::Info,
            t!("versions.import_dir_hint").to_string(),
        ))
        .child(render_dir_picker(&path_display, tokens, cx))
        .child(render_name_and_mc_row(page, tokens))
        .child(
            div()
                .flex()
                .flex_row()
                .flex_wrap()
                .items_center()
                .gap(px(8.0))
                .children(loaders.into_iter().map(|(id, kind, label)| {
                    mode_chip(id, label.to_string(), cur_loader == kind, tokens).on_click(
                        cx.listener(move |this, _, _, cx| {
                            this.import_panel.draft.loader_kind = kind;
                            cx.notify();
                        }),
                    )
                })),
        )
        .child(render_loader_ver_if_needed(page, cur_loader, tokens))
        .child(render_submit_row(include_saves, importing, tokens, cx))
}

fn render_dir_picker(
    path_display: &str,
    tokens: ThemeTokens,
    cx: &mut Context<InstancesPage>,
) -> impl IntoElement {
    div()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(10.0))
        .child(
            Button::new("inst-import-browse-dir")
                .icon(IconName::FolderOpen)
                .label(t!("versions.import_pick_dir").to_string())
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
                            let _ = window_handle.update(cx, |_, window, cx| {
                                let _ = weak.update(cx, |this, cx| {
                                    let cur_name =
                                        this.import_panel.name_input.read(cx).value().to_string();
                                    if cur_name.trim().is_empty() {
                                        let inferred = infer_dir_display_name(&dir);
                                        this.import_panel.name_input.update(cx, |s, cx| {
                                            s.set_value(inferred, window, cx);
                                        });
                                    }
                                    this.import_panel.draft.source_path = Some(dir);
                                    cx.notify();
                                });
                            });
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
                .child(path_display.to_owned()),
        )
}

fn render_name_and_mc_row(page: &InstancesPage, tokens: ThemeTokens) -> impl IntoElement {
    div()
        .flex()
        .flex_row()
        .gap(px(12.0))
        .child(
            div()
                .flex_1()
                .flex()
                .flex_col()
                .gap(px(6.0))
                .child(form_label(
                    t!("downloads.instance_name").to_string(),
                    tokens,
                ))
                .child(Input::new(&page.import_panel.name_input)),
        )
        .child(
            div()
                .w(px(180.0))
                .flex()
                .flex_col()
                .gap(px(6.0))
                .child(form_label(
                    t!("versions.import_mc_version").to_string(),
                    tokens,
                ))
                .child(Input::new(&page.import_panel.mc_input)),
        )
}

fn render_loader_ver_if_needed(
    page: &InstancesPage,
    cur_loader: LoaderKind,
    tokens: ThemeTokens,
) -> impl IntoElement {
    if cur_loader == LoaderKind::Vanilla {
        return div();
    }
    div()
        .flex()
        .flex_col()
        .gap(px(6.0))
        .child(form_label(
            t!("versions.import_loader_version").to_string(),
            tokens,
        ))
        .child(Input::new(&page.import_panel.loader_ver_input))
}

fn render_submit_row(
    include_saves: bool,
    importing: bool,
    tokens: ThemeTokens,
    cx: &mut Context<InstancesPage>,
) -> impl IntoElement {
    div()
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .gap(px(12.0))
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(8.0))
                .child(
                    Switch::new("inst-import-include-saves")
                        .checked(include_saves)
                        .on_change(cx.listener(|this, checked: &bool, _, cx| {
                            this.import_panel.draft.include_saves = *checked;
                            cx.notify();
                        })),
                )
                .child(
                    div()
                        .text_size(px(12.5))
                        .text_color(tokens.text_primary)
                        .child(t!("versions.import_include_saves").to_string()),
                ),
        )
        .child(
            Button::new("inst-import-dir-submit")
                .primary()
                .disabled(importing)
                .icon(IconName::Upload)
                .label(if importing {
                    t!("versions.importing").to_string()
                } else {
                    t!("versions.import_external_action").to_string()
                })
                .on_click(cx.listener(|this, _, _, cx| {
                    let raw_name = this.import_panel.name_input.read(cx).value().to_string();
                    let raw_mc = this.import_panel.mc_input.read(cx).value().to_string();
                    let raw_ld = this
                        .import_panel
                        .loader_ver_input
                        .read(cx)
                        .value()
                        .to_string();
                    match validate_external_import_form(
                        this.import_panel.draft.source_path.as_deref(),
                        &raw_name,
                        &raw_mc,
                        this.import_panel.draft.loader_kind,
                        &raw_ld,
                        this.import_panel.draft.include_saves,
                    ) {
                        Ok(req) => {
                            version_transfer::import_external_instance(cx, req);
                            this.import_panel.draft.open = false;
                            this.import_panel.draft.source_path = None;
                            cx.notify();
                        }
                        Err(key) => {
                            AppState::push_toast(cx, ToastKind::Warning, t!(key).to_string());
                        }
                    }
                })),
        )
}

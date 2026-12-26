//! 实例设置页「名称、复制与外部导入」管理卡片。

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::Input;
use gpui_kit::component::switch::Switch;
use gpui_kit::{Context, IntoElement, ParentElement, Styled, div, px};
use rust_i18n::t;
use silex_core::instance::InstanceRecord;

use crate::components::SectionCard;
use crate::pages::versions::VersionsPage;
use crate::pages::versions::settings::field_label;
use crate::state::versions::actions as version_actions;
use crate::state::{AppState, ToastKind, validate_duplicate_name, validate_rename_name};
use crate::theme::SilexTheme;

/// 渲染实例改名、硬链接快速复制与外部导入快捷入口卡片。
pub(crate) fn render_manage_panel(
    page: &VersionsPage,
    inst: &InstanceRecord,
    cx: &mut Context<VersionsPage>,
) -> impl IntoElement {
    let tokens = SilexTheme::tokens(cx);
    let rename_id = inst.manifest.id.clone();
    let current_name = inst.manifest.name.clone();
    let dup_id = inst.manifest.id.clone();
    let include_saves = page.draft.duplicate_include_saves;

    SectionCard::new()
        .title(t!("versions.manage_title").to_string())
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(6.0))
                .child(field_label(t!("versions.rename_label").to_string(), tokens))
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(8.0))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .child(Input::new(&page.rename_input)),
                        )
                        .child(
                            Button::new("inst-rename-save")
                                .primary()
                                .label(t!("versions.rename_save").to_string())
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    let raw = this.rename_input.read(cx).value().to_string();
                                    match validate_rename_name(&current_name, &raw) {
                                        Ok(next) => version_actions::rename_instance(
                                            cx,
                                            rename_id.clone(),
                                            next,
                                        ),
                                        Err(key) => {
                                            AppState::push_toast(
                                                cx,
                                                ToastKind::Warning,
                                                t!(key).to_string(),
                                            );
                                        }
                                    }
                                })),
                        ),
                )
                .child(
                    div()
                        .text_size(px(11.5))
                        .text_color(tokens.text_muted)
                        .child(t!("versions.rename_id_note", id = inst.manifest.id).to_string()),
                ),
        )
        .child(
            div()
                .pt(px(12.0))
                .border_t_1()
                .border_color(tokens.border_subtle)
                .flex()
                .flex_col()
                .gap(px(8.0))
                .child(field_label(
                    t!("versions.duplicate_label").to_string(),
                    tokens,
                ))
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(8.0))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .child(Input::new(&page.duplicate_name_input)),
                        )
                        .child(
                            Button::new("inst-duplicate-run")
                                .icon(IconName::Copy)
                                .label(t!("versions.duplicate").to_string())
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    let raw =
                                        this.duplicate_name_input.read(cx).value().to_string();
                                    match validate_duplicate_name(&raw) {
                                        Ok(name) => version_actions::duplicate_instance(
                                            cx,
                                            dup_id.clone(),
                                            name,
                                            this.draft.duplicate_include_saves,
                                        ),
                                        Err(key) => {
                                            AppState::push_toast(
                                                cx,
                                                ToastKind::Warning,
                                                t!(key).to_string(),
                                            );
                                        }
                                    }
                                })),
                        ),
                )
                .child(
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
                                    Switch::new("inst-duplicate-saves")
                                        .checked(include_saves)
                                        .on_change(cx.listener(|this, checked: &bool, _, cx| {
                                            this.draft.duplicate_include_saves = *checked;
                                            cx.notify();
                                        })),
                                )
                                .child(
                                    div()
                                        .text_size(px(12.0))
                                        .text_color(tokens.text_secondary)
                                        .child(t!("versions.duplicate_include_saves").to_string()),
                                ),
                        )
                        .child(
                            Button::new("inst-open-import-shortcut")
                                .icon(IconName::Upload)
                                .label(t!("versions.import_instance").to_string())
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.import_draft.open = true;
                                    let versions = cx.global::<AppState>().versions.clone();
                                    versions.update(cx, |s, cx| s.close_detail(cx));
                                    cx.notify();
                                })),
                        ),
                )
                .child(
                    div()
                        .text_size(px(11.5))
                        .text_color(tokens.text_muted)
                        .child(t!("versions.duplicate_hint").to_string()),
                ),
        )
}

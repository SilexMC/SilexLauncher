//! 实例设置页「实例管理」卡片（左下卡：复制实例与危险删除实例）。

use gpui_kit::Anchor;
use gpui_kit::assets::IconName;
use gpui_kit::component::Disableable as _;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::Input;
use gpui_kit::component::popover::Popover;
use gpui_kit::component::switch::Switch;
use gpui_kit::{Context, Entity, FontWeight, IntoElement, ParentElement, Styled, div, px};
use rust_i18n::t;

use crate::app::{AppState, ToastKind};
use crate::features::instances::core::actions as version_actions;
use crate::features::instances::core::helpers::{
    suggest_unique_duplicate_name, validate_duplicate_name,
};
use crate::features::instances::settings_tab::{field_label, settings_card};
use crate::features::instances::{InstanceStoreGlobal, InstancesPage};
use crate::ui::theme::{SilexTheme, ThemeTokens};

/// 实例管理卡片的互斥变更交互状态。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ManageCardState {
    /// 空闲态，可发起复制或首次点击删除。
    Idle,
    /// 当前实例处于待二次确认删除态。
    ConfirmDelete,
    /// 正在执行实例复制任务（复制与删除均禁用）。
    Duplicating,
    /// 正在执行实例删除任务（复制与删除均禁用）。
    Deleting,
}

/// 渲染「实例管理」左文右钮行容器（可选底部分隔线）。
fn manage_action_row(
    title: String,
    desc: String,
    with_bottom_border: bool,
    tokens: ThemeTokens,
    control: impl IntoElement,
) -> impl IntoElement {
    let row = div()
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .gap(px(14.0));
    let row = if with_bottom_border {
        row.py(px(10.0))
            .border_b_1()
            .border_color(tokens.border_subtle)
    } else {
        row.pt(px(10.0))
    };

    row.child(
        div()
            .flex()
            .flex_col()
            .gap(px(2.0))
            .child(
                div()
                    .text_size(px(13.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(tokens.text_strong)
                    .child(title),
            )
            .child(
                div()
                    .text_size(px(11.5))
                    .text_color(tokens.text_muted)
                    .child(desc),
            ),
    )
    .child(control)
}

/// 渲染复制实例弹出确认表单。
fn render_duplicate_popover(
    include_saves: bool,
    popover_open: bool,
    state: ManageCardState,
    entity: Entity<InstancesPage>,
    tokens: ThemeTokens,
) -> impl IntoElement {
    let entity_open = entity.clone();
    let duplicating = matches!(state, ManageCardState::Duplicating);
    let busy = matches!(
        state,
        ManageCardState::Duplicating | ManageCardState::Deleting
    );
    let trigger_label = if duplicating {
        t!("versions.duplicating").to_string()
    } else {
        t!("versions.duplicate").to_string()
    };

    Popover::new("inst-duplicate-popover")
        .anchor(Anchor::TopRight)
        .open(popover_open && !busy)
        .on_open_change(move |next_open, window, cx| {
            let want_open = *next_open;
            if want_open {
                let suggested = {
                    let store = InstanceStoreGlobal::entity(cx).read(cx);
                    if store.is_mutating_instance() {
                        entity_open.update(cx, |this, cx| {
                            this.settings.draft.duplicate_popover_open = false;
                            cx.notify();
                        });
                        return;
                    }
                    store.editing_instance().map(|inst| {
                        let base_default = t!(
                            "versions.duplicate_default_name",
                            name = inst.manifest.name.as_str()
                        )
                        .to_string();
                        let existing_names: Vec<&str> = store
                            .instances
                            .iter()
                            .map(|item| item.manifest.name.as_str())
                            .collect();
                        suggest_unique_duplicate_name(&base_default, &existing_names)
                    })
                };
                entity_open.update(cx, |this, cx| {
                    if let Some(name) = suggested {
                        this.settings
                            .duplicate_name_input
                            .update(cx, |s, cx| s.set_value(name, window, cx));
                    }
                    this.settings.draft.duplicate_popover_open = true;
                    cx.notify();
                });
            } else {
                entity_open.update(cx, |this, cx| {
                    this.settings.draft.duplicate_popover_open = false;
                    cx.notify();
                });
            }
        })
        .trigger(
            Button::new("inst-duplicate-trigger")
                .min_w(px(108.0))
                .h(px(34.0))
                .icon(IconName::Copy)
                .label(trigger_label)
                .disabled(busy),
        )
        .content(move |_, _, cx| {
            let dup_input = entity.read(cx).settings.duplicate_name_input.clone();
            let entity_toggle = entity.clone();
            let entity_run = entity.clone();
            let confirm_label = if duplicating {
                t!("versions.duplicating").to_string()
            } else {
                t!("versions.duplicate").to_string()
            };
            div()
                .w(px(280.0))
                .p(px(12.0))
                .flex()
                .flex_col()
                .gap(px(10.0))
                .child(field_label(
                    t!("versions.duplicate_label").to_string(),
                    tokens,
                ))
                .child(Input::new(&dup_input))
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap(px(8.0))
                        .child(
                            div()
                                .text_size(px(12.0))
                                .text_color(tokens.text_secondary)
                                .child(t!("versions.duplicate_include_saves").to_string()),
                        )
                        .child(
                            Switch::new("inst-duplicate-saves")
                                .checked(include_saves)
                                .on_change(move |checked: &bool, _, cx| {
                                    let val = *checked;
                                    entity_toggle.update(cx, |this, cx| {
                                        this.settings.draft.duplicate_include_saves = val;
                                        cx.notify();
                                    });
                                }),
                        ),
                )
                .child(
                    Button::new("inst-duplicate-confirm")
                        .w_full()
                        .primary()
                        .icon(IconName::Copy)
                        .label(confirm_label)
                        .disabled(busy)
                        .on_click(move |_, _, cx| {
                            let Some(dup_id) = InstanceStoreGlobal::entity(cx)
                                .read(cx)
                                .editing_instance()
                                .map(|i| i.manifest.id.clone())
                            else {
                                return;
                            };
                            let (raw, copy_saves) = entity_run.read_with(cx, |this, cx| {
                                (
                                    this.settings
                                        .duplicate_name_input
                                        .read(cx)
                                        .value()
                                        .to_string(),
                                    this.settings.draft.duplicate_include_saves,
                                )
                            });
                            match validate_duplicate_name(&raw) {
                                Ok(name) => {
                                    entity_run.update(cx, |this, cx| {
                                        this.settings.draft.duplicate_popover_open = false;
                                        cx.notify();
                                    });
                                    version_actions::duplicate_instance(
                                        cx, dup_id, name, copy_saves,
                                    );
                                }
                                Err(key) => {
                                    AppState::push_toast(
                                        cx,
                                        ToastKind::Warning,
                                        t!(key).to_string(),
                                    );
                                }
                            }
                        }),
                )
        })
}

/// 渲染二段确认删除实例按钮（删除或复制进行中时进入禁用态）。
fn render_delete_button(state: ManageCardState) -> impl IntoElement {
    let busy = matches!(
        state,
        ManageCardState::Duplicating | ManageCardState::Deleting
    );
    let confirm_delete = matches!(state, ManageCardState::ConfirmDelete);
    let label = match state {
        ManageCardState::Deleting => t!("versions.deleting").to_string(),
        ManageCardState::ConfirmDelete => t!("versions.confirm_delete").to_string(),
        ManageCardState::Idle | ManageCardState::Duplicating => t!("versions.delete").to_string(),
    };

    Button::new("inst-settings-delete")
        .danger()
        .min_w(px(108.0))
        .h(px(34.0))
        .icon(IconName::Trash)
        .label(label)
        .disabled(busy)
        .on_click(move |_, _, cx| {
            let store = InstanceStoreGlobal::entity(cx);
            if store.read(cx).is_mutating_instance() {
                return;
            }
            let Some(delete_id) = store
                .read(cx)
                .editing_instance()
                .map(|i| i.manifest.id.clone())
            else {
                return;
            };
            if confirm_delete {
                version_actions::delete_instance(cx, delete_id);
            } else {
                store.update(cx, |s, cx| {
                    s.confirm_delete_id = Some(delete_id);
                    cx.notify();
                });
            }
        })
}

/// 左下卡片：「实例管理」（左文右钮列表项：复制实例 + 危险删除实例）。
pub(crate) fn render_manage_card(
    page: &InstancesPage,
    state: ManageCardState,
    cx: &mut Context<InstancesPage>,
) -> impl IntoElement {
    let tokens = SilexTheme::tokens(cx);
    let include_saves = page.settings.draft.duplicate_include_saves;
    let popover_open = page.settings.draft.duplicate_popover_open;
    let entity = cx.entity();

    settings_card(t!("versions.settings_manage_title").to_string(), tokens)
        .flex_shrink_0()
        .child(manage_action_row(
            t!("versions.duplicate").to_string(),
            t!("versions.settings_duplicate_desc").to_string(),
            true,
            tokens,
            render_duplicate_popover(include_saves, popover_open, state, entity, tokens),
        ))
        .child(manage_action_row(
            t!("versions.delete").to_string(),
            t!("versions.settings_delete_desc").to_string(),
            false,
            tokens,
            render_delete_button(state),
        ))
}

//! 实例设置页「基本信息」（右侧等高卡）与「实例管理」（左下卡）。

use gpui_kit::Anchor;
use gpui_kit::assets::IconName;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::Icon;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::Input;
use gpui_kit::component::popover::Popover;
use gpui_kit::component::switch::Switch;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Context, FontWeight, InteractiveElement, IntoElement, ParentElement, PathPromptOptions,
    StatefulInteractiveElement, Styled, div, px,
};
use rust_i18n::t;
use silex_core::instance::InstanceRecord;

use crate::components::{PixelBlock, PixelBlockKind};
use crate::pages::instances::settings::{field_label, recessed_input, settings_card};
use crate::pages::instances::{InstancesPage, render_instance_avatar};
use crate::state::instances::actions as version_actions;
use crate::state::instances::helpers::validate_duplicate_name;
use crate::state::instances::loader_badge_label;
use crate::state::instances::transfer as version_transfer;
use crate::state::{AppState, ToastKind};
use crate::theme::{LayoutTokens, SilexTheme};

/// 右侧卡片：「基本信息」（图标更换 + 默认图标选择 + 实例名称 + 实例元信息摘要，撑满右栏与左栏等高）。
pub(crate) fn render_basic_info_card(
    page: &InstancesPage,
    inst: &InstanceRecord,
    cx: &mut Context<InstancesPage>,
) -> impl IntoElement {
    let tokens = SilexTheme::tokens(cx);
    let mono = cx.theme().mono_font_family.clone();
    let has_custom = inst.manifest.icon_path.is_some();
    let current_builtin = inst
        .manifest
        .icon_path
        .as_deref()
        .and_then(PixelBlockKind::from_builtin_path)
        .unwrap_or_else(|| {
            if inst.manifest.icon_path.is_none() {
                PixelBlockKind::from_seed(&inst.manifest.id)
            } else {
                // 自定义图片时不高亮任何内置图标
                PixelBlockKind::Grass
            }
        });
    let using_custom_file = inst.manifest.icon_path.as_deref().is_some_and(|p| {
        PixelBlockKind::from_builtin_path(p).is_none() && !p.as_os_str().is_empty()
    });
    let pick_id_icon = inst.manifest.id.clone();
    let pick_id_link = inst.manifest.id.clone();
    let reset_id = inst.manifest.id.clone();
    let builtin_inst_id = inst.manifest.id.clone();
    let loader_text = loader_badge_label(&inst.manifest.loader).unwrap_or_else(|| "原版".to_owned());

    let open_icon_picker = |id: String, cx: &mut gpui_kit::App| {
        let receiver = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: None,
        });
        cx.spawn(async move |cx| {
            if let Ok(Ok(Some(paths))) = receiver.await
                && let Some(file) = paths.into_iter().next()
            {
                cx.update(|cx| {
                    version_transfer::set_instance_icon(cx, id, file);
                });
            }
        })
        .detach();
    };

    settings_card("基本信息", tokens)
        .flex_1()
        .child(
            div()
                .pt(px(14.0))
                .flex()
                .flex_col()
                .gap(px(14.0))
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(14.0))
                        .child(
                            div()
                                .id("inst-icon-preview-pick")
                                .group("inst-icon-box")
                                .relative()
                                .size(px(68.0))
                                .flex_shrink_0()
                                .rounded(px(12.0))
                                .overflow_hidden()
                                .flex()
                                .items_center()
                                .justify_center()
                                .cursor_pointer()
                                .hover(move |s| s.opacity(0.96))
                                .on_click(move |_, _, cx| {
                                    open_icon_picker(pick_id_icon.clone(), cx)
                                })
                                .child(render_instance_avatar(inst, 68.0, 12.0))
                                .child(
                                    div()
                                        .absolute()
                                        .inset_0()
                                        .rounded(px(12.0))
                                        .bg(tokens.surface_scrim)
                                        .opacity(0.0)
                                        .group_hover("inst-icon-box", |s| s.opacity(1.0))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .child(
                                            Icon::new(IconName::Upload)
                                                .size(px(16.0))
                                                .text_color(tokens.text_strong),
                                        ),
                                ),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .gap(px(6.0))
                                .child(field_label("实例名称", tokens))
                                .child(recessed_input(&page.rename_input, tokens).w_full())
                                .child(
                                    div()
                                        .flex()
                                        .flex_row()
                                        .items_center()
                                        .gap(px(6.0))
                                        .text_size(px(11.5))
                                        .text_color(tokens.text_muted)
                                        .child(
                                            div()
                                                .id("inst-icon-change-link")
                                                .cursor_pointer()
                                                .hover(move |s| s.text_color(tokens.accent))
                                                .on_click(move |_, _, cx| {
                                                    open_icon_picker(pick_id_link.clone(), cx);
                                                })
                                                .child("更换图标"),
                                        )
                                        .child("·")
                                        .child(
                                            div()
                                                .id("inst-icon-reset-link")
                                                .when(has_custom, |el| {
                                                    el.cursor_pointer()
                                                        .hover(move |s| {
                                                            s.text_color(tokens.text_primary)
                                                        })
                                                        .on_click(move |_, _, cx| {
                                                            version_transfer::clear_instance_icon(
                                                                cx,
                                                                reset_id.clone(),
                                                            );
                                                        })
                                                })
                                                .when(!has_custom, |el| el.opacity(0.45))
                                                .child(t!("versions.icon_reset").to_string()),
                                        ),
                                ),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(8.0))
                        .child(field_label("默认图标", tokens))
                        .child(div().flex().flex_row().flex_wrap().gap(px(8.0)).children(
                            PixelBlockKind::ALL.into_iter().enumerate().map(|(idx, kind)| {
                                let selected = !using_custom_file && current_builtin == kind;
                                let target_id = builtin_inst_id.clone();
                                div()
                                    .id(("inst-builtin-icon", idx))
                                    .p(px(3.0))
                                    .rounded(px(9.0))
                                    .border_2()
                                    .border_color(if selected {
                                        tokens.accent
                                    } else {
                                        tokens.border_subtle
                                    })
                                    .cursor_pointer()
                                    .hover(move |s| {
                                        s.border_color(if selected {
                                            tokens.accent
                                        } else {
                                            tokens.border_strong
                                        })
                                    })
                                    .on_click(move |_, _, cx| {
                                        version_transfer::set_instance_builtin_icon(
                                            cx,
                                            target_id.clone(),
                                            kind,
                                        );
                                    })
                                    .child(PixelBlock::new(kind, 28.0).rounded(px(5.0)))
                            }),
                        )),
                )
                .child(
                    div()
                        .pt(px(12.0))
                        .border_t_1()
                        .border_color(tokens.border_subtle)
                        .flex()
                        .flex_col()
                        .gap(px(8.0))
                        .child(meta_kv_row(
                            "游戏版本",
                            format!("MC {}", inst.manifest.mc_version),
                            mono.clone(),
                            tokens,
                        ))
                        .child(meta_kv_row("模组加载器", loader_text, mono.clone(), tokens))
                        .child(meta_kv_row(
                            "实例目录 ID",
                            inst.manifest.id.clone(),
                            mono,
                            tokens,
                        )),
                ),
        )
}

fn meta_kv_row(
    key: &'static str,
    val: String,
    mono: gpui_kit::SharedString,
    tokens: crate::theme::ThemeTokens,
) -> impl IntoElement {
    div()
        .w_full()
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .gap(px(8.0))
        .child(
            div()
                .text_size(px(12.0))
                .text_color(tokens.text_muted)
                .child(key),
        )
        .child(
            div()
                .font_family(mono)
                .text_size(px(12.0))
                .text_color(tokens.text_primary)
                .child(val),
        )
}

/// 左下卡片：「实例管理」（左文右钮列表项：复制实例 + 描边幽灵红删除实例）。
pub(crate) fn render_manage_card(
    page: &InstancesPage,
    inst: &InstanceRecord,
    confirm_delete: bool,
    cx: &mut Context<InstancesPage>,
) -> impl IntoElement {
    let tokens = SilexTheme::tokens(cx);
    let dup_id = inst.manifest.id.clone();
    let delete_id = inst.manifest.id.clone();
    let dup_input = page.duplicate_name_input.clone();
    let include_saves = page.draft.duplicate_include_saves;
    let entity = cx.entity().clone();

    settings_card("实例管理", tokens)
        .flex_1()
        // 复制实例行
        .child(
            div()
                .py(px(12.0))
                .border_b_1()
                .border_color(tokens.border_subtle)
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .gap(px(14.0))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(2.0))
                        .child(
                            div()
                                .text_size(px(13.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(tokens.text_strong)
                                .child(t!("versions.duplicate").to_string()),
                        )
                        .child(
                            div()
                                .text_size(px(11.5))
                                .text_color(tokens.text_muted)
                                .child("创建一个包含当前模组与配置的完整副本"),
                        ),
                )
                .child(
                    Popover::new("inst-duplicate-popover")
                        .anchor(Anchor::TopRight)
                        .trigger(
                            Button::new("inst-duplicate-trigger")
                                .w(px(108.0))
                                .h(px(34.0))
                                .icon(IconName::Copy)
                                .label(t!("versions.duplicate").to_string()),
                        )
                        .content(move |_, _, _| {
                            let dup_input = dup_input.clone();
                            let dup_id = dup_id.clone();
                            let entity_toggle = entity.clone();
                            let entity_run = entity.clone();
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
                                                .child(
                                                    t!("versions.duplicate_include_saves")
                                                        .to_string(),
                                                ),
                                        )
                                        .child(
                                            Switch::new("inst-duplicate-saves")
                                                .checked(include_saves)
                                                .on_change(move |checked: &bool, _, cx| {
                                                    let val = *checked;
                                                    entity_toggle.update(cx, |this, cx| {
                                                        this.draft.duplicate_include_saves = val;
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
                                        .label(t!("versions.duplicate").to_string())
                                        .on_click(move |_, _, cx| {
                                            let (raw, copy_saves) =
                                                entity_run.read_with(cx, |this, cx| {
                                                    (
                                                        this.duplicate_name_input
                                                            .read(cx)
                                                            .value()
                                                            .to_string(),
                                                        this.draft.duplicate_include_saves,
                                                    )
                                                });
                                            match validate_duplicate_name(&raw) {
                                                Ok(name) => version_actions::duplicate_instance(
                                                    cx,
                                                    dup_id.clone(),
                                                    name,
                                                    copy_saves,
                                                ),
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
                        }),
                ),
        )
        // 删除实例行
        .child(
            div()
                .pt(px(12.0))
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .gap(px(14.0))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(2.0))
                        .child(
                            div()
                                .text_size(px(13.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(tokens.text_strong)
                                .child(t!("versions.delete").to_string()),
                        )
                        .child(
                            div()
                                .text_size(px(11.5))
                                .text_color(tokens.text_muted)
                                .child("永久移除此实例及本地存档，该操作不可恢复"),
                        ),
                )
                .child(
                    div()
                        .id("inst-settings-delete")
                        .flex_shrink_0()
                        .min_w(px(108.0))
                        .h(px(34.0))
                        .px(px(12.0))
                        .rounded(LayoutTokens::radius_sm())
                        .bg(tokens.status_danger_solid)
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_center()
                        .gap(px(6.0))
                        .text_size(px(13.0))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(tokens.accent_fg)
                        .cursor_pointer()
                        .hover(|s| s.opacity(0.88))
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
                        .child(Icon::new(IconName::Trash).size(px(14.0)))
                        .child(if confirm_delete {
                            t!("versions.confirm_delete").to_string()
                        } else {
                            t!("versions.delete").to_string()
                        }),
                ),
        )
}

//! 实例详情页「设置」标签视图（改名、硬链接复制、自定义图标、运行参数与安全删除）。

mod manage_panel;
mod runtime_form;

use gpui_kit::assets::IconName;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::Disableable as _;
use gpui_kit::component::button::Button;
use gpui_kit::{
    Context, ElementId, FontWeight, InteractiveElement, IntoElement, ParentElement,
    PathPromptOptions, Styled, div, px,
};
use rust_i18n::t;
use silex_core::instance::InstanceRecord;

use crate::pages::instances::{InstancesPage, render_instance_avatar};
use crate::state::AppState;
use crate::state::instances::transfer as version_transfer;
use crate::theme::{LayoutTokens, SilexTheme, ThemeTokens};

/// 渲染双栏实例设置标签（左侧管理与运行表单，右侧自定义图标卡片）。
pub(crate) fn render_settings_tab(
    page: &InstancesPage,
    inst: &InstanceRecord,
    cx: &mut Context<InstancesPage>,
) -> impl IntoElement {
    let versions = cx.global::<AppState>().instances.read(cx);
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
                .max_w(px(700.0))
                .flex()
                .flex_col()
                .gap(px(16.0))
                .child(manage_panel::render_manage_panel(page, inst, cx))
                .child(runtime_form::render_runtime_form(
                    page,
                    inst,
                    &javas,
                    confirm_delete,
                    cx,
                )),
        )
        .child(render_icon_card(inst, cx))
}

fn render_icon_card(inst: &InstanceRecord, cx: &mut Context<InstancesPage>) -> impl IntoElement {
    let tokens = SilexTheme::tokens(cx);
    let mono = cx.theme().mono_font_family.clone();
    let has_custom = inst.manifest.icon_path.is_some();
    let pick_id = inst.manifest.id.clone();
    let reset_id = inst.manifest.id.clone();

    div()
        .w(px(184.0))
        .flex_shrink_0()
        .p(px(16.0))
        .rounded(LayoutTokens::radius_card())
        .bg(tokens.surface_card)
        .border_1()
        .border_color(tokens.border_card)
        .shadow(tokens.shadow_card())
        .flex()
        .flex_col()
        .items_center()
        .gap(px(10.0))
        .child(
            div()
                .size(px(108.0))
                .rounded(LayoutTokens::radius_card())
                .bg(tokens.surface_item)
                .border_1()
                .border_color(tokens.border_subtle)
                .flex()
                .items_center()
                .justify_center()
                .overflow_hidden()
                .child(render_instance_avatar(inst, 76.0, 12.0)),
        )
        .child(
            div()
                .w_full()
                .flex()
                .flex_col()
                .items_center()
                .gap(px(2.0))
                .child(
                    div()
                        .max_w(px(152.0))
                        .overflow_hidden()
                        .text_size(px(12.5))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(tokens.text_strong)
                        .child(inst.manifest.name.clone()),
                )
                .child(
                    div()
                        .max_w(px(152.0))
                        .overflow_hidden()
                        .font_family(mono)
                        .text_size(px(10.5))
                        .text_color(tokens.text_muted)
                        .child(inst.manifest.id.clone()),
                ),
        )
        .child(
            div()
                .w_full()
                .flex()
                .flex_col()
                .gap(px(6.0))
                .child(
                    Button::new("inst-icon-choose")
                        .w_full()
                        .icon(IconName::FolderOpen)
                        .label(t!("versions.icon_choose").to_string())
                        .on_click(move |_, _, cx| {
                            let id = pick_id.clone();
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
                        }),
                )
                .child(
                    Button::new("inst-icon-reset")
                        .w_full()
                        .disabled(!has_custom)
                        .label(t!("versions.icon_reset").to_string())
                        .on_click(move |_, _, cx| {
                            version_transfer::clear_instance_icon(cx, reset_id.clone());
                        }),
                ),
        )
        .child(
            div()
                .text_size(px(10.5))
                .text_color(tokens.text_muted)
                .child(t!("versions.icon_hint").to_string()),
        )
}

/// 实例设置表单共用字段标题。
pub(super) fn field_label(text: impl Into<String>, tokens: ThemeTokens) -> gpui_kit::Div {
    div()
        .text_size(px(12.5))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(tokens.text_strong)
        .child(text.into())
}

/// 实例设置表单共用选项胶囊。
pub(super) fn option_chip(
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

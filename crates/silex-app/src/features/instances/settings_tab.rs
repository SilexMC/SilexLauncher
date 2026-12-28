//! 实例详情页「设置」标签视图（紧凑双栏零滚动：左侧运行环境与实例管理 + 右侧基本信息 + 统一脏状态悬浮底栏）。

mod basic_info_card;
mod manage_card;
mod runtime_form;

use gpui_kit::assets::IconName;
use gpui_kit::component::Icon;
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::{
    AnyElement, Context, ElementId, Entity, FontWeight, InteractiveElement, IntoElement,
    ParentElement, StatefulInteractiveElement, Styled, div, px,
};
use rust_i18n::t;
use silex_core::instance::InstanceRecord;

use crate::features::instances::InstancesPage;
use crate::features::instances::core::actions as version_actions;
use crate::features::instances::core::helpers::validate_rename_name;
use crate::state::{AppState, ToastKind};
use crate::ui::theme::{LayoutTokens, SilexTheme, ThemeTokens};

/// 渲染紧凑双栏零滚动实例设置页（左：运行环境 + 实例管理；右：基本信息）。
pub(crate) fn render_settings_tab(
    page: &InstancesPage,
    inst: &InstanceRecord,
    cx: &mut Context<InstancesPage>,
) -> impl IntoElement {
    let versions = crate::features::instances::InstanceStoreGlobal::entity(cx).read(cx);
    let javas = versions.javas.clone();
    let confirm_delete = versions.confirm_delete_id.as_deref() == Some(inst.manifest.id.as_str());

    div()
        .w_full()
        .flex()
        .flex_row()
        .items_stretch()
        .gap(px(16.0))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(14.0))
                .child(runtime_form::render_java_card(page, &javas, cx))
                .child(manage_card::render_manage_card(
                    page,
                    inst,
                    confirm_delete,
                    cx,
                )),
        )
        .child(
            div()
                .w(px(330.0))
                .flex_shrink_0()
                .flex()
                .flex_col()
                .child(basic_info_card::render_basic_info_card(page, inst, cx)),
        )
}

/// 判断当前设置页表单与已持久化实例配置之间是否存在未保存变更。
pub(crate) fn is_settings_dirty(
    page: &InstancesPage,
    inst: &InstanceRecord,
    cx: &Context<InstancesPage>,
) -> bool {
    let name_val = page.rename_input.read(cx).value().to_string();
    if name_val.trim() != inst.manifest.name.trim() {
        return true;
    }

    let draft_java = page
        .draft
        .manual_java
        .then(|| page.draft.java_path.clone())
        .flatten();
    draft_java != inst.manifest.overrides.java_path
}

/// 渲染设置页统一的脏状态悬浮底栏（仅在有未保存改动时出现，一键保存名称与运行环境）。
pub(crate) fn render_settings_dirty_bar(
    page: &InstancesPage,
    inst: &InstanceRecord,
    cx: &mut Context<InstancesPage>,
) -> AnyElement {
    if !is_settings_dirty(page, inst, cx) {
        return div().into_any_element();
    }

    let tokens = SilexTheme::tokens(cx);
    let inst_for_reset = inst.clone();
    let inst_for_save = inst.clone();

    div()
        .absolute()
        .bottom(px(16.0))
        .left_0()
        .right_0()
        .px(px(24.0))
        .flex()
        .justify_center()
        .child(
            div()
                .w_full()
                .max_w(px(620.0))
                .px(px(16.0))
                .py(px(10.0))
                .rounded(LayoutTokens::radius_card())
                .bg(tokens.surface_card_elevated)
                .border_1()
                .border_color(tokens.border_strong)
                .shadow(tokens.shadow_popover())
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
                        .child(div().size(px(7.0)).rounded_full().bg(tokens.accent))
                        .child(
                            div()
                                .text_size(px(13.0))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(tokens.text_primary)
                                .child(t!("versions.settings_unsaved_changes").to_string()),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(8.0))
                        .child(
                            div()
                                .id("inst-settings-dirty-reset")
                                .h(px(32.0))
                                .px(px(12.0))
                                .rounded(LayoutTokens::radius_sm())
                                .bg(tokens.surface_item)
                                .border_1()
                                .border_color(tokens.border_subtle)
                                .flex()
                                .items_center()
                                .text_size(px(12.5))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(tokens.text_secondary)
                                .cursor_pointer()
                                .hover(move |s| {
                                    s.bg(tokens.surface_item_hover)
                                        .text_color(tokens.text_primary)
                                })
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.reset_settings_form(&inst_for_reset, window, cx);
                                }))
                                .child(t!("versions.settings_reset").to_string()),
                        )
                        .child(
                            div()
                                .id("inst-settings-dirty-save")
                                .h(px(32.0))
                                .px(px(14.0))
                                .rounded(LayoutTokens::radius_sm())
                                .bg(tokens.accent)
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(6.0))
                                .text_size(px(12.5))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(tokens.accent_fg)
                                .cursor_pointer()
                                .hover(move |s| s.bg(tokens.accent_hover))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    save_all_settings(this, &inst_for_save, cx);
                                }))
                                .child(
                                    Icon::new(IconName::Check)
                                        .size(px(13.0))
                                        .text_color(tokens.accent_fg),
                                )
                                .child(t!("versions.settings_save_changes").to_string()),
                        ),
                ),
        )
        .into_any_element()
}

fn save_all_settings(page: &InstancesPage, inst: &InstanceRecord, cx: &mut Context<InstancesPage>) {
    let raw_name = page.rename_input.read(cx).value().to_string();
    let name_changed = raw_name.trim() != inst.manifest.name.trim();
    let next_name = if name_changed {
        match validate_rename_name(&inst.manifest.name, &raw_name) {
            Ok(valid) => Some(valid),
            Err(key) => {
                AppState::push_toast(cx, ToastKind::Warning, t!(key).to_string());
                return;
            }
        }
    } else {
        None
    };

    let java_path = page
        .draft
        .manual_java
        .then(|| page.draft.java_path.clone())
        .flatten();
    let mut cfg = inst.manifest.overrides.clone();
    let java_changed = cfg.java_path != java_path;
    cfg.java_path = java_path;

    let id = inst.manifest.id.clone();
    if let Some(next) = next_name {
        version_actions::rename_instance(cx, id.clone(), next);
    }
    if java_changed {
        version_actions::save_instance_config(cx, id, cfg);
    }
}

/// 统一设置分组卡片容器（紧凑内边距 + 1px 细腻描边 + 轻投影）。
pub(super) fn settings_card(title: impl Into<String>, tokens: ThemeTokens) -> gpui_kit::Div {
    div()
        .w_full()
        .p(px(16.0))
        .rounded(LayoutTokens::radius_card())
        .bg(tokens.surface_card)
        .border_1()
        .border_color(tokens.border_card)
        .shadow(tokens.shadow_card())
        .flex()
        .flex_col()
        .child(
            div()
                .pb(px(10.0))
                .border_b_1()
                .border_color(tokens.border_subtle)
                .text_size(px(13.5))
                .font_weight(FontWeight::BOLD)
                .text_color(tokens.text_strong)
                .child(title.into()),
        )
}

/// 实例设置表单共用字段标题（紧凑清晰，与输入框保持 6px 间距）。
pub(super) fn field_label(text: impl Into<String>, tokens: ThemeTokens) -> gpui_kit::Div {
    div()
        .text_size(px(12.0))
        .font_weight(FontWeight::MEDIUM)
        .text_color(tokens.text_secondary)
        .child(text.into())
}

/// 内凹感输入框外壳（比卡片稍深一阶）。
pub(super) fn recessed_input(state: &Entity<InputState>, tokens: ThemeTokens) -> gpui_kit::Div {
    div()
        .h(px(34.0))
        .px(px(10.0))
        .rounded(LayoutTokens::radius_sm())
        .bg(tokens.surface_input)
        .border_1()
        .border_color(tokens.border_card)
        .flex()
        .items_center()
        .child(
            div().flex_1().min_w_0().child(
                Input::new(state)
                    .appearance(false)
                    .bordered(false)
                    .focus_bordered(false),
            ),
        )
}

/// 轻量快捷选择小胶囊（用于 Java 快捷选中）。
pub(super) fn preset_chip(
    id: impl Into<ElementId>,
    label: impl Into<String>,
    active: bool,
    tokens: ThemeTokens,
) -> gpui_kit::Stateful<gpui_kit::Div> {
    div()
        .id(id)
        .h(px(28.0))
        .px(px(10.0))
        .rounded(LayoutTokens::radius_xs())
        .bg(if active {
            tokens.accent_soft
        } else {
            tokens.surface_input
        })
        .border_1()
        .border_color(if active {
            tokens.accent
        } else {
            tokens.border_subtle
        })
        .flex()
        .items_center()
        .text_size(px(11.5))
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
        .hover(move |s| {
            if active {
                s
            } else {
                s.bg(tokens.surface_item_hover)
                    .text_color(tokens.text_primary)
            }
        })
        .child(label.into())
}

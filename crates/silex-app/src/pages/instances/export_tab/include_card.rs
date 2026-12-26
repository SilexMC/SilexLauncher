//! `.mrpack` 导出页右侧「包含内容」开关卡片。

use gpui_kit::component::switch::Switch;
use gpui_kit::{App, Context, IntoElement, ParentElement, Styled, Window, div, px};
use rust_i18n::t;

use crate::components::SectionCard;
use crate::pages::instances::InstancesPage;
use crate::theme::ThemeTokens;

/// 渲染导出包含内容开关列表卡片。
pub(super) fn render_include_card(
    page: &InstancesPage,
    content_count: usize,
    tokens: ThemeTokens,
    cx: &mut Context<InstancesPage>,
) -> impl IntoElement {
    let inc = &page.export_draft.include;
    SectionCard::new()
        .title(t!("versions.export_include").to_string())
        .subtitle(format!("{}: {}", t!("versions.tab_content"), content_count))
        .child(include_row(
            "exp-inc-mods",
            "mods/".to_owned(),
            inc.mods,
            tokens,
            cx.listener(|this, checked: &bool, _, cx| {
                this.export_draft.include.mods = *checked;
                cx.notify();
            }),
        ))
        .child(include_row(
            "exp-inc-res",
            "resourcepacks/".to_owned(),
            inc.resourcepacks,
            tokens,
            cx.listener(|this, checked: &bool, _, cx| {
                this.export_draft.include.resourcepacks = *checked;
                cx.notify();
            }),
        ))
        .child(include_row(
            "exp-inc-shd",
            "shaderpacks/".to_owned(),
            inc.shaderpacks,
            tokens,
            cx.listener(|this, checked: &bool, _, cx| {
                this.export_draft.include.shaderpacks = *checked;
                cx.notify();
            }),
        ))
        .child(include_row(
            "exp-inc-cfg",
            "config/".to_owned(),
            inc.config,
            tokens,
            cx.listener(|this, checked: &bool, _, cx| {
                this.export_draft.include.config = *checked;
                cx.notify();
            }),
        ))
        .child(include_row(
            "exp-inc-opt",
            "options.txt".to_owned(),
            inc.options_txt,
            tokens,
            cx.listener(|this, checked: &bool, _, cx| {
                this.export_draft.include.options_txt = *checked;
                cx.notify();
            }),
        ))
        .child(include_row(
            "exp-inc-saves",
            t!("versions.export_include_saves").to_string(),
            inc.saves,
            tokens,
            cx.listener(|this, checked: &bool, _, cx| {
                this.export_draft.include.saves = *checked;
                cx.notify();
            }),
        ))
        .child(include_row(
            "exp-inc-disabled",
            t!("versions.export_include_disabled").to_string(),
            inc.include_disabled,
            tokens,
            cx.listener(|this, checked: &bool, _, cx| {
                this.export_draft.include.include_disabled = *checked;
                cx.notify();
            }),
        ))
}

fn include_row(
    id: &'static str,
    label: String,
    checked: bool,
    tokens: ThemeTokens,
    on_change: impl Fn(&bool, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    div()
        .w(px(232.0))
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .gap(px(10.0))
        .child(
            div()
                .text_size(px(12.5))
                .text_color(tokens.text_primary)
                .child(label),
        )
        .child(Switch::new(id).checked(checked).on_change(on_change))
}

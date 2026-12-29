//! `.mrpack` 导出页右侧「打包清单与导出操作区」独立卡片。
//!
//! 采用紧凑 Checkbox 列表替代高噪音开关，数量为 0 的分类自动弱化，底部闭环承载输出文件名预览与导出按钮。

use gpui_kit::assets::IconName;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::Icon;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, ClickEvent, Context, FontWeight, InteractiveElement, IntoElement, ParentElement,
    SharedString, StatefulInteractiveElement, Styled, Window, div, px,
};
use rust_i18n::t;

use super::export_footer::render_export_footer;
use crate::features::instances::InstancesPage;
use crate::ui::theme::{LayoutTokens, ThemeTokens};

/// 实例当前各类型内容数量统计，用于右侧「包含内容」徽章展示。
pub(super) struct ExportContentCounts {
    pub(super) mods: usize,
    pub(super) disabled_mods: usize,
    pub(super) resourcepacks: usize,
    pub(super) shaderpacks: usize,
}

enum CheckboxRowMeta {
    Count(usize),
    Path(&'static str),
}

/// 导出页右侧打包清单卡片渲染上下文。
pub(super) struct ExportIncludeCardCtx {
    pub(super) instance_id: String,
    pub(super) preview_name: String,
    pub(super) exporting: bool,
    pub(super) is_standalone_optifine: bool,
    pub(super) counts: ExportContentCounts,
    pub(super) tokens: ThemeTokens,
}

/// 单条导出包含项复选框行属性。
struct ExportIncludeRowProps {
    id: &'static str,
    label: String,
    meta: CheckboxRowMeta,
    checked: bool,
}

/// 渲染导出页右侧闭环卡片（包含内容复选清单 + 输出文件预览 + 导出按钮）。
pub(super) fn render_include_card(
    page: &InstancesPage,
    ctx: ExportIncludeCardCtx,
    cx: &mut Context<InstancesPage>,
) -> impl IntoElement {
    let ExportIncludeCardCtx {
        instance_id,
        preview_name,
        exporting,
        is_standalone_optifine,
        counts,
        tokens,
    } = ctx;
    let mono = cx.theme().mono_font_family.clone();
    let inc = &page.export_panel.draft.include;
    let enabled_total = [
        inc.mods,
        inc.include_disabled,
        inc.resourcepacks,
        inc.shaderpacks,
        inc.config,
        inc.options_txt,
        inc.saves,
    ]
    .into_iter()
    .filter(|&v| v)
    .count();

    div()
        .w(px(316.0))
        .flex_shrink_0()
        .p(px(16.0))
        .rounded(LayoutTokens::radius_card())
        .bg(tokens.surface_card)
        .border_1()
        .border_color(tokens.border_card)
        .shadow(tokens.shadow_card())
        .flex()
        .flex_col()
        .justify_between()
        .child(
            div()
                .flex()
                .flex_col()
                .child(
                    div()
                        .pb(px(10.0))
                        .border_b_1()
                        .border_color(tokens.border_subtle)
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap(px(8.0))
                        .child(
                            div()
                                .text_size(px(13.5))
                                .font_weight(FontWeight::BOLD)
                                .text_color(tokens.text_strong)
                                .child(t!("versions.export_include").to_string()),
                        )
                        .child(
                            div()
                                .px(px(8.0))
                                .py(px(1.5))
                                .rounded_full()
                                .bg(tokens.accent_soft)
                                .font_family(mono.clone())
                                .text_size(px(11.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(tokens.accent)
                                .child(format!("{enabled_total} / 7")),
                        ),
                )
                .child(
                    div()
                        .py(px(6.0))
                        .flex()
                        .flex_col()
                        .gap(px(1.0))
                        .child(checkbox_row(
                            ExportIncludeRowProps {
                                id: "exp-inc-mods",
                                label: t!("versions.filter_mods").to_string(),
                                meta: CheckboxRowMeta::Count(counts.mods),
                                checked: inc.mods,
                            },
                            mono.clone(),
                            tokens,
                            cx.listener(|this, _, _, cx| {
                                this.export_panel.draft.include.mods =
                                    !this.export_panel.draft.include.mods;
                                cx.notify();
                            }),
                        ))
                        .child(checkbox_row(
                            ExportIncludeRowProps {
                                id: "exp-inc-disabled",
                                label: t!("versions.export_inc_disabled_mods").to_string(),
                                meta: CheckboxRowMeta::Count(counts.disabled_mods),
                                checked: inc.include_disabled,
                            },
                            mono.clone(),
                            tokens,
                            cx.listener(|this, _, _, cx| {
                                this.export_panel.draft.include.include_disabled =
                                    !this.export_panel.draft.include.include_disabled;
                                cx.notify();
                            }),
                        ))
                        .child(checkbox_row(
                            ExportIncludeRowProps {
                                id: "exp-inc-res",
                                label: t!("versions.filter_resourcepacks").to_string(),
                                meta: CheckboxRowMeta::Count(counts.resourcepacks),
                                checked: inc.resourcepacks,
                            },
                            mono.clone(),
                            tokens,
                            cx.listener(|this, _, _, cx| {
                                this.export_panel.draft.include.resourcepacks =
                                    !this.export_panel.draft.include.resourcepacks;
                                cx.notify();
                            }),
                        ))
                        .child(checkbox_row(
                            ExportIncludeRowProps {
                                id: "exp-inc-shd",
                                label: t!("versions.filter_shaders").to_string(),
                                meta: CheckboxRowMeta::Count(counts.shaderpacks),
                                checked: inc.shaderpacks,
                            },
                            mono.clone(),
                            tokens,
                            cx.listener(|this, _, _, cx| {
                                this.export_panel.draft.include.shaderpacks =
                                    !this.export_panel.draft.include.shaderpacks;
                                cx.notify();
                            }),
                        ))
                        .child(checkbox_row(
                            ExportIncludeRowProps {
                                id: "exp-inc-cfg",
                                label: t!("versions.export_inc_config").to_string(),
                                meta: CheckboxRowMeta::Path("config"),
                                checked: inc.config,
                            },
                            mono.clone(),
                            tokens,
                            cx.listener(|this, _, _, cx| {
                                this.export_panel.draft.include.config =
                                    !this.export_panel.draft.include.config;
                                cx.notify();
                            }),
                        ))
                        .child(checkbox_row(
                            ExportIncludeRowProps {
                                id: "exp-inc-opt",
                                label: t!("versions.export_inc_options").to_string(),
                                meta: CheckboxRowMeta::Path("options.txt"),
                                checked: inc.options_txt,
                            },
                            mono.clone(),
                            tokens,
                            cx.listener(|this, _, _, cx| {
                                this.export_panel.draft.include.options_txt =
                                    !this.export_panel.draft.include.options_txt;
                                cx.notify();
                            }),
                        ))
                        .child(checkbox_row(
                            ExportIncludeRowProps {
                                id: "exp-inc-saves",
                                label: t!("versions.export_inc_saves").to_string(),
                                meta: CheckboxRowMeta::Path("saves"),
                                checked: inc.saves,
                            },
                            mono.clone(),
                            tokens,
                            cx.listener(|this, _, _, cx| {
                                this.export_panel.draft.include.saves =
                                    !this.export_panel.draft.include.saves;
                                cx.notify();
                            }),
                        )),
                ),
        )
        .child(render_export_footer(
            instance_id,
            preview_name,
            exporting,
            is_standalone_optifine,
            mono,
            tokens,
            cx,
        ))
}

fn checkbox_box(checked: bool, muted: bool, tokens: ThemeTokens) -> impl IntoElement {
    div()
        .size(px(16.0))
        .flex_shrink_0()
        .rounded(px(4.5))
        .bg(if checked {
            tokens.accent
        } else {
            tokens.surface_input
        })
        .border_1()
        .border_color(if checked {
            tokens.accent
        } else if muted {
            tokens.border_subtle
        } else {
            tokens.border_strong
        })
        .flex()
        .items_center()
        .justify_center()
        .when(checked, |el| {
            el.child(
                Icon::new(IconName::Check)
                    .size(px(11.0))
                    .text_color(tokens.accent_fg),
            )
        })
}

/// 统一的导出清单复选框行（支持数量徽章或目录路径标签）。
fn checkbox_row(
    props: ExportIncludeRowProps,
    mono: SharedString,
    tokens: ThemeTokens,
    on_toggle: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    let ExportIncludeRowProps {
        id,
        label,
        meta,
        checked,
    } = props;
    let is_empty_unchecked = matches!(meta, CheckboxRowMeta::Count(0)) && !checked;
    let badge = match meta {
        CheckboxRowMeta::Count(count) => div()
            .px(px(7.0))
            .py(px(1.5))
            .rounded_full()
            .bg(if count > 0 {
                tokens.surface_item
            } else {
                gpui_kit::transparent_black()
            })
            .font_family(mono)
            .text_size(px(11.0))
            .text_color(if count > 0 {
                tokens.text_secondary
            } else {
                tokens.text_subtle
            })
            .child(t!("versions.export_inc_count", count = count).to_string()),
        CheckboxRowMeta::Path(path_tag) => div()
            .font_family(mono)
            .text_size(px(11.0))
            .text_color(tokens.text_muted)
            .child(path_tag),
    };

    div()
        .id(id)
        .w_full()
        .px(px(6.0))
        .py(px(5.0))
        .rounded(LayoutTokens::radius_xs())
        .cursor_pointer()
        .hover(move |s| s.bg(tokens.surface_item))
        .on_click(on_toggle)
        .when(is_empty_unchecked, |el| el.opacity(0.55))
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
                .gap(px(9.0))
                .child(checkbox_box(checked, is_empty_unchecked, tokens))
                .child(
                    div()
                        .text_size(px(13.0))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(if is_empty_unchecked {
                            tokens.text_muted
                        } else {
                            tokens.text_primary
                        })
                        .child(label),
                ),
        )
        .child(badge)
}

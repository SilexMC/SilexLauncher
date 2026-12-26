//! `.mrpack` 导出页右侧「打包清单与导出操作区」独立卡片。
//!
//! 采用紧凑 Checkbox 列表替代高噪音开关，数量为 0 的分类自动弱化，底部闭环承载输出文件名预览与导出按钮。

use gpui_kit::assets::IconName;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::Icon;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, Context, FontWeight, InteractiveElement, IntoElement, ParentElement, PathPromptOptions,
    StatefulInteractiveElement, Styled, Window, div, px,
};
use rust_i18n::t;
use silex_content::modpack::MrpackExportOptions;

use crate::pages::instances::InstancesPage;
use crate::state::instances::transfer as version_transfer;
use crate::theme::{LayoutTokens, ThemeTokens};

/// 实例当前各类型内容数量统计，用于右侧「包含内容」徽章展示。
pub(super) struct ExportContentCounts {
    pub(super) mods: usize,
    pub(super) disabled_mods: usize,
    pub(super) resourcepacks: usize,
    pub(super) shaderpacks: usize,
}

/// 渲染导出页右侧闭环卡片（包含内容复选清单 + 输出文件预览 + 导出按钮）。
#[allow(clippy::too_many_arguments)]
pub(super) fn render_include_card(
    page: &InstancesPage,
    instance_id: String,
    preview_name: String,
    exporting: bool,
    is_standalone_optifine: bool,
    counts: ExportContentCounts,
    tokens: ThemeTokens,
    cx: &mut Context<InstancesPage>,
) -> impl IntoElement {
    let mono = cx.theme().mono_font_family.clone();
    let inc = &page.export_draft.include;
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
                .child(checkbox_count_row(
                    "exp-inc-mods",
                    "模组",
                    counts.mods,
                    inc.mods,
                    mono.clone(),
                    tokens,
                    cx.listener(|this, _, _, cx| {
                        this.export_draft.include.mods = !this.export_draft.include.mods;
                        cx.notify();
                    }),
                ))
                .child(checkbox_count_row(
                    "exp-inc-disabled",
                    "已禁用模组",
                    counts.disabled_mods,
                    inc.include_disabled,
                    mono.clone(),
                    tokens,
                    cx.listener(|this, _, _, cx| {
                        this.export_draft.include.include_disabled =
                            !this.export_draft.include.include_disabled;
                        cx.notify();
                    }),
                ))
                .child(checkbox_count_row(
                    "exp-inc-res",
                    "资源包",
                    counts.resourcepacks,
                    inc.resourcepacks,
                    mono.clone(),
                    tokens,
                    cx.listener(|this, _, _, cx| {
                        this.export_draft.include.resourcepacks =
                            !this.export_draft.include.resourcepacks;
                        cx.notify();
                    }),
                ))
                .child(checkbox_count_row(
                    "exp-inc-shd",
                    "光影包",
                    counts.shaderpacks,
                    inc.shaderpacks,
                    mono.clone(),
                    tokens,
                    cx.listener(|this, _, _, cx| {
                        this.export_draft.include.shaderpacks =
                            !this.export_draft.include.shaderpacks;
                        cx.notify();
                    }),
                ))
                .child(checkbox_path_row(
                    "exp-inc-cfg",
                    "配置文件",
                    "config",
                    inc.config,
                    mono.clone(),
                    tokens,
                    cx.listener(|this, _, _, cx| {
                        this.export_draft.include.config = !this.export_draft.include.config;
                        cx.notify();
                    }),
                ))
                .child(checkbox_path_row(
                    "exp-inc-opt",
                    "游戏选项",
                    "options.txt",
                    inc.options_txt,
                    mono.clone(),
                    tokens,
                    cx.listener(|this, _, _, cx| {
                        this.export_draft.include.options_txt =
                            !this.export_draft.include.options_txt;
                        cx.notify();
                    }),
                ))
                        .child(checkbox_path_row(
                            "exp-inc-saves",
                            "单人存档",
                            "saves",
                            inc.saves,
                            mono.clone(),
                            tokens,
                            cx.listener(|this, _, _, cx| {
                                this.export_draft.include.saves = !this.export_draft.include.saves;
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

#[allow(clippy::too_many_arguments)]
fn checkbox_count_row(
    id: &'static str,
    label: &'static str,
    count: usize,
    checked: bool,
    mono: gpui_kit::SharedString,
    tokens: ThemeTokens,
    on_toggle: impl Fn(&gpui_kit::ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    let is_empty_unchecked = count == 0 && !checked;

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
        .child(
            div()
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
                .child(format!("{count} 项")),
        )
}

#[allow(clippy::too_many_arguments)]
fn checkbox_path_row(
    id: &'static str,
    label: &'static str,
    path_tag: &'static str,
    checked: bool,
    mono: gpui_kit::SharedString,
    tokens: ThemeTokens,
    on_toggle: impl Fn(&gpui_kit::ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    div()
        .id(id)
        .w_full()
        .px(px(6.0))
        .py(px(5.0))
        .rounded(LayoutTokens::radius_xs())
        .cursor_pointer()
        .hover(move |s| s.bg(tokens.surface_item))
        .on_click(on_toggle)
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
                .child(checkbox_box(checked, false, tokens))
                .child(
                    div()
                        .text_size(px(13.0))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(tokens.text_primary)
                        .child(label),
                ),
        )
        .child(
            div()
                .font_family(mono)
                .text_size(px(11.0))
                .text_color(tokens.text_muted)
                .child(path_tag),
        )
}

fn render_export_footer(
    export_id: String,
    file_name_for_save: String,
    exporting: bool,
    is_standalone_optifine: bool,
    mono: gpui_kit::SharedString,
    tokens: ThemeTokens,
    cx: &mut Context<InstancesPage>,
) -> impl IntoElement {
    let disabled = exporting || is_standalone_optifine;
    let preview_label = file_name_for_save.clone();

    div()
        .pt(px(10.0))
        .mt(px(4.0))
        .border_t_1()
        .border_color(tokens.border_subtle)
        .flex()
        .flex_col()
        .gap(px(8.0))
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(4.0))
                .child(
                    div()
                        .text_size(px(11.5))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(tokens.text_muted)
                        .child("输出文件"),
                )
                .child(
                    div()
                        .w_full()
                        .px(px(10.0))
                        .py(px(6.0))
                        .rounded(LayoutTokens::radius_sm())
                        .bg(tokens.surface_input)
                        .border_1()
                        .border_color(tokens.border_subtle)
                        .font_family(mono)
                        .text_size(px(11.5))
                        .text_color(tokens.text_secondary)
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .child(preview_label),
                ),
        )
        .child(
            div()
                .id("inst-export-submit")
                .w_full()
                .h(px(36.0))
                .rounded(LayoutTokens::radius_sm())
                .bg(tokens.accent)
                .when(disabled, |el| el.opacity(0.5))
                .flex()
                .flex_row()
                .items_center()
                .justify_center()
                .gap(px(7.0))
                .text_size(px(13.0))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(tokens.accent_fg)
                .when(!disabled, |el| {
                    el.cursor_pointer()
                        .hover(move |s| s.bg(tokens.accent_hover))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            let pack_name = this.export_name_input.read(cx).value().to_string();
                            let ver_raw = this.export_version_input.read(cx).value().to_string();
                            let summary_raw =
                                this.export_summary_input.read(cx).value().to_string();
                            let pack_version = if ver_raw.trim().is_empty() {
                                "1.0.0".to_owned()
                            } else {
                                ver_raw.trim().to_owned()
                            };
                            let options = MrpackExportOptions {
                                pack_name: Some(pack_name.trim().to_owned())
                                    .filter(|s| !s.is_empty()),
                                pack_version,
                                summary: Some(summary_raw.trim().to_owned())
                                    .filter(|s| !s.is_empty()),
                                include: this.export_draft.include.clone(),
                                resolve_modrinth_online: this.export_draft.resolve_modrinth_online,
                            };
                            let id = export_id.clone();
                            let file_name = file_name_for_save.clone();
                            let receiver = cx.prompt_for_paths(PathPromptOptions {
                                files: false,
                                directories: true,
                                multiple: false,
                                prompt: None,
                            });
                            cx.spawn(async move |_, cx| {
                                if let Ok(Ok(Some(paths))) = receiver.await
                                    && let Some(dir) = paths.into_iter().next()
                                {
                                    let out_path = dir.join(file_name);
                                    cx.update(|cx| {
                                        version_transfer::export_instance_mrpack(
                                            cx, id, out_path, options,
                                        );
                                    });
                                }
                            })
                            .detach();
                        }))
                })
                .child(
                    Icon::new(IconName::Upload)
                        .size(px(14.0))
                        .text_color(tokens.accent_fg),
                )
                .child(if exporting {
                    t!("versions.exporting").to_string()
                } else {
                    "导出整合包".to_owned()
                }),
        )
}

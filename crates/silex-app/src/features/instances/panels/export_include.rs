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
use silex_content::modpack::ExportFormat;

use super::export_footer::render_export_footer;
use crate::features::instances::InstancesPage;
use crate::ui::theme::{LayoutTokens, ThemeTokens};

/// 实例当前各类型内容数量统计，用于右侧「包含内容」徽章展示。
pub(super) struct ExportContentCounts {
    pub(super) mods: usize,
    pub(super) shaderpacks: usize,
    pub(super) resourcepacks: usize,
    pub(super) tacz: usize,
    pub(super) saves: usize,
    pub(super) has_servers: bool,
}

enum CheckboxRowMeta {
    Count(usize),
    Path(&'static str),
}

/// 导出页右侧打包清单卡片渲染上下文。
pub(super) struct ExportIncludeCardCtx {
    pub(super) preview_name: String,
    pub(super) exporting: bool,
    pub(super) is_standalone_optifine: bool,
    pub(super) counts: ExportContentCounts,
    pub(super) tokens: ThemeTokens,
}

#[derive(Clone, Copy)]
enum IncludeField {
    BundleLauncher,
    Servers,
    Saves,
    Mods,
    ShaderPacks,
    ResourcePacks,
    Tacz,
    Config,
    OptionsTxt,
}

#[cfg(target_os = "windows")]
const LAUNCHER_BIN_BADGE: &str = "SilexLauncher.exe";
#[cfg(not(target_os = "windows"))]
const LAUNCHER_BIN_BADGE: &str = "SilexLauncher";

/// 单条导出包含项复选框行属性。
struct ExportIncludeRowProps {
    id: &'static str,
    label: String,
    meta: CheckboxRowMeta,
    checked: bool,
    disabled: bool,
    field: IncludeField,
}

/// 渲染导出页右侧闭环卡片（包含内容复选清单 + 输出文件预览 + 导出按钮）。
pub(super) fn render_include_card(
    page: &InstancesPage,
    ctx: ExportIncludeCardCtx,
    cx: &mut Context<InstancesPage>,
) -> impl IntoElement {
    let ExportIncludeCardCtx {
        preview_name,
        exporting,
        is_standalone_optifine,
        counts,
        tokens,
    } = ctx;
    let mono = cx.theme().mono_font_family.clone();
    let draft = &page.export_panel.draft;
    let inc = &draft.include;
    let mut rows = Vec::with_capacity(9);
    if draft.format == ExportFormat::SilexZip {
        rows.push(ExportIncludeRowProps {
            id: "exp-inc-launcher",
            label: t!("versions.export_inc_launcher").to_string(),
            meta: CheckboxRowMeta::Path(LAUNCHER_BIN_BADGE),
            checked: draft.bundle_launcher,
            disabled: false,
            field: IncludeField::BundleLauncher,
        });
    }
    rows.extend([
        ExportIncludeRowProps {
            id: "exp-inc-servers",
            label: t!("versions.export_inc_servers").to_string(),
            meta: CheckboxRowMeta::Path("servers.dat"),
            checked: inc.include_servers && counts.has_servers,
            disabled: !counts.has_servers,
            field: IncludeField::Servers,
        },
        ExportIncludeRowProps {
            id: "exp-inc-saves",
            label: t!("versions.export_inc_saves").to_string(),
            meta: CheckboxRowMeta::Count(counts.saves),
            checked: inc.instance.saves && counts.saves > 0,
            disabled: counts.saves == 0,
            field: IncludeField::Saves,
        },
        ExportIncludeRowProps {
            id: "exp-inc-mods",
            label: t!("versions.filter_mods").to_string(),
            meta: CheckboxRowMeta::Count(counts.mods),
            checked: inc.content.mods && counts.mods > 0,
            disabled: counts.mods == 0,
            field: IncludeField::Mods,
        },
        ExportIncludeRowProps {
            id: "exp-inc-shd",
            label: t!("versions.filter_shaders").to_string(),
            meta: CheckboxRowMeta::Count(counts.shaderpacks),
            checked: inc.content.shaderpacks && counts.shaderpacks > 0,
            disabled: counts.shaderpacks == 0,
            field: IncludeField::ShaderPacks,
        },
        ExportIncludeRowProps {
            id: "exp-inc-res",
            label: t!("versions.filter_resourcepacks").to_string(),
            meta: CheckboxRowMeta::Count(counts.resourcepacks),
            checked: inc.content.resourcepacks && counts.resourcepacks > 0,
            disabled: counts.resourcepacks == 0,
            field: IncludeField::ResourcePacks,
        },
        ExportIncludeRowProps {
            id: "exp-inc-tacz",
            label: t!("versions.export_inc_tacz").to_string(),
            meta: CheckboxRowMeta::Count(counts.tacz),
            checked: inc.include_tacz && counts.tacz > 0,
            disabled: counts.tacz == 0,
            field: IncludeField::Tacz,
        },
        ExportIncludeRowProps {
            id: "exp-inc-cfg",
            label: t!("versions.export_inc_config").to_string(),
            meta: CheckboxRowMeta::Path("config"),
            checked: inc.instance.config,
            disabled: false,
            field: IncludeField::Config,
        },
        ExportIncludeRowProps {
            id: "exp-inc-opt",
            label: t!("versions.export_inc_options").to_string(),
            meta: CheckboxRowMeta::Path("options.txt"),
            checked: inc.instance.options_txt,
            disabled: false,
            field: IncludeField::OptionsTxt,
        },
    ]);
    let total_rows = rows.len();
    let enabled_total = rows.iter().filter(|r| r.checked && !r.disabled).count();

    div()
        .w(px(316.0))
        .flex_shrink_0()
        .min_h_0()
        .overflow_hidden()
        .p(px(14.0))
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
                        .pb(px(8.0))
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
                                .child(format!("{enabled_total} / {total_rows}")),
                        ),
                )
                .child(div().py(px(4.0)).flex().flex_col().gap(px(1.0)).children(
                    rows.into_iter().map(|row| {
                        let field = row.field;
                        checkbox_row(
                            row,
                            mono.clone(),
                            tokens,
                            cx.listener(move |this, _, _, cx| {
                                let draft = &mut this.export_panel.draft;
                                let inc = &mut draft.include;
                                match field {
                                    IncludeField::BundleLauncher => {
                                        draft.bundle_launcher = !draft.bundle_launcher
                                    }
                                    IncludeField::Servers => {
                                        inc.include_servers = !inc.include_servers
                                    }
                                    IncludeField::Saves => inc.instance.saves = !inc.instance.saves,
                                    IncludeField::Mods => inc.content.mods = !inc.content.mods,
                                    IncludeField::ShaderPacks => {
                                        inc.content.shaderpacks = !inc.content.shaderpacks
                                    }
                                    IncludeField::ResourcePacks => {
                                        inc.content.resourcepacks = !inc.content.resourcepacks
                                    }
                                    IncludeField::Tacz => inc.include_tacz = !inc.include_tacz,
                                    IncludeField::Config => {
                                        inc.instance.config = !inc.instance.config
                                    }
                                    IncludeField::OptionsTxt => {
                                        inc.instance.options_txt = !inc.instance.options_txt
                                    }
                                }
                                cx.notify();
                            }),
                        )
                    }),
                )),
        )
        .child(render_export_footer(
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
        disabled,
        field: _,
    } = props;
    let effective_checked = checked && !disabled;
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
            .text_color(if disabled {
                tokens.text_subtle
            } else {
                tokens.text_muted
            })
            .child(path_tag),
    };

    div()
        .id(id)
        .w_full()
        .px(px(6.0))
        .py(px(3.5))
        .rounded(LayoutTokens::radius_xs())
        .when(!disabled, |el| {
            el.cursor_pointer()
                .hover(move |s| s.bg(tokens.surface_item))
                .on_click(on_toggle)
        })
        .when(disabled, |el| el.opacity(0.5))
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
                .child(checkbox_box(effective_checked, disabled, tokens))
                .child(
                    div()
                        .text_size(px(12.5))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(if disabled {
                            tokens.text_muted
                        } else {
                            tokens.text_primary
                        })
                        .child(label),
                ),
        )
        .child(badge)
}

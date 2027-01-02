//! 实例详情页「导出」标签视图（双卡片闭环结构：左统一配置卡 + 右打包清单与导出操作卡）。

use super::export_footer as footer;
use super::export_include as include_card;

use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::input::Input;
use gpui_kit::component::switch::Switch;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, FontWeight, InteractiveElement, IntoElement, ParentElement,
    StatefulInteractiveElement, Styled, div, px,
};
use rust_i18n::t;
use silex_content::modpack::ExportFormat;
use silex_core::instance::{InstanceRecord, LoaderKind};

use crate::features::instances::core::helpers::build_export_filename;
use crate::features::instances::{InstanceStoreGlobal, InstancesPage, ResourcesStoreGlobal};
use crate::ui::theme::{LayoutTokens, SilexTheme, ThemeTokens};
use crate::ui::widgets::{InlineHint, Tone, recessed_input};

/// 渲染双栏闭环 `.mrpack` 整合包导出页（左：统一配置卡片；右：打包清单与导出操作卡片）。
pub(crate) fn render_export_tab(
    page: &InstancesPage,
    inst: &InstanceRecord,
    cx: &mut Context<InstancesPage>,
) -> impl IntoElement {
    let tokens = SilexTheme::tokens(cx);
    let counts = {
        let res = ResourcesStoreGlobal::entity(cx).read(cx);
        let items = &res.active.items;
        let count_enabled = |target: silex_content::store::ResourceKind| {
            items
                .iter()
                .filter(|v| v.reference.kind == target && v.reference.enabled)
                .count()
        };
        include_card::ExportContentCounts {
            mods: count_enabled(silex_content::store::ResourceKind::Mod),
            shaderpacks: count_enabled(silex_content::store::ResourceKind::ShaderPack),
            resourcepacks: count_enabled(silex_content::store::ResourceKind::ResourcePack),
            tacz: res.active.export_probe.tacz_pack_count,
            saves: res.active.export_probe.saves_count,
            has_servers: res.active.export_probe.has_servers_dat,
        }
    };
    let (exporting, last_report_banner) = {
        let v = InstanceStoreGlobal::entity(cx).read(cx);
        (
            v.exporting,
            v.last_export_report
                .as_ref()
                .map(|r| footer::render_last_export_banner(r).into_any_element()),
        )
    };
    let version_raw = page.export_panel.version_input.read(cx).value();
    let preview_name = build_export_filename(
        &inst.manifest.id,
        &version_raw,
        page.export_panel.draft.format,
    );
    let is_standalone_optifine = inst.manifest.loader.kind == LoaderKind::OptiFine;

    div()
        .flex_1()
        .min_h_0()
        .w_full()
        .flex()
        .flex_row()
        .items_stretch()
        .gap(px(14.0))
        .child(render_left_config_card(
            page,
            is_standalone_optifine,
            last_report_banner,
            cx,
        ))
        .child(include_card::render_include_card(
            page,
            include_card::ExportIncludeCardCtx {
                preview_name,
                exporting,
                is_standalone_optifine,
                counts,
                tokens,
            },
            cx,
        ))
}

fn render_left_config_card(
    page: &InstancesPage,
    is_standalone_optifine: bool,
    last_report_banner: Option<AnyElement>,
    cx: &mut Context<InstancesPage>,
) -> impl IntoElement {
    let tokens = SilexTheme::tokens(cx);
    let mono = cx.theme().mono_font_family.clone();
    let resolve_online = page.export_panel.draft.resolve_modrinth_online;

    div()
        .flex_1()
        .min_w_0()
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
        // 区块一：导出格式
        .child(
            div()
                .pb(px(10.0))
                .border_b_1()
                .border_color(tokens.border_subtle)
                .flex()
                .flex_col()
                .gap(px(6.0))
                .child(section_title(
                    t!("versions.export_format").to_string(),
                    tokens,
                ))
                .child(render_format_cards(
                    page.export_panel.draft.format,
                    mono,
                    tokens,
                    cx,
                )),
        )
        // 区块二：整合包元数据（名称 + 版本 3:1 同行，下方紧凑文本域）
        .child(
            div()
                .py(px(10.0))
                .border_b_1()
                .border_color(tokens.border_subtle)
                .flex()
                .flex_col()
                .gap(px(8.0))
                .child(
                    div()
                        .w_full()
                        .flex()
                        .flex_row()
                        .items_start()
                        .gap(px(12.0))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .gap(px(4.0))
                                .child(field_label(t!("versions.export_name").to_string(), tokens))
                                .child(
                                    recessed_input(&page.export_panel.name_input, 32.0, tokens)
                                        .w_full(),
                                ),
                        )
                        .child(
                            div()
                                .w(px(136.0))
                                .flex_shrink_0()
                                .flex()
                                .flex_col()
                                .gap(px(4.0))
                                .child(field_label(
                                    t!("versions.export_version").to_string(),
                                    tokens,
                                ))
                                .child(
                                    recessed_input(&page.export_panel.version_input, 32.0, tokens)
                                        .w_full(),
                                ),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(4.0))
                        .child(field_label(
                            t!("versions.export_summary_label").to_string(),
                            tokens,
                        ))
                        .child(
                            div()
                                .w_full()
                                .h(px(40.0))
                                .px(px(10.0))
                                .py(px(4.0))
                                .rounded(LayoutTokens::radius_sm())
                                .bg(tokens.surface_input)
                                .border_1()
                                .border_color(tokens.border_card)
                                .child(
                                    Input::new(&page.export_panel.summary_input)
                                        .appearance(false)
                                        .bordered(false)
                                        .focus_bordered(false),
                                ),
                        ),
                ),
        )
        // 区块三：高级选项与状态提示
        .child(
            div()
                .pt(px(10.0))
                .flex()
                .flex_col()
                .gap(px(6.0))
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
                                .flex_col()
                                .gap(px(3.0))
                                .child(
                                    div()
                                        .text_size(px(13.0))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(tokens.text_strong)
                                        .child(t!("versions.export_online_slim").to_string()),
                                )
                                .child(
                                    div()
                                        .text_size(px(11.5))
                                        .text_color(tokens.text_muted)
                                        .child(t!("versions.export_online_slim_desc").to_string()),
                                ),
                        )
                        .child(
                            Switch::new("inst-export-resolve-online")
                                .checked(resolve_online)
                                .on_change(cx.listener(|this, checked: &bool, _, cx| {
                                    this.export_panel.draft.resolve_modrinth_online = *checked;
                                    cx.notify();
                                })),
                        ),
                )
                .when(is_standalone_optifine, |col| {
                    col.child(InlineHint::new(
                        Tone::Warning,
                        t!("versions.export_optifine_unsupported").to_string(),
                    ))
                })
                .when_some(last_report_banner, ParentElement::child),
        )
}

struct FormatCardProps {
    id: &'static str,
    title: String,
    ext_badge: &'static str,
    desc: String,
    active: bool,
}

fn render_format_cards(
    selected: ExportFormat,
    mono: gpui_kit::SharedString,
    tokens: ThemeTokens,
    cx: &mut Context<InstancesPage>,
) -> impl IntoElement {
    div()
        .w_full()
        .flex()
        .flex_row()
        .gap(px(12.0))
        .child(
            format_card(
                FormatCardProps {
                    id: "inst-export-fmt-silex",
                    title: t!("versions.export_fmt_silex_title").to_string(),
                    ext_badge: ".zip",
                    desc: t!("versions.export_fmt_silex_desc").to_string(),
                    active: selected == ExportFormat::SilexZip,
                },
                mono.clone(),
                tokens,
            )
            .on_click(cx.listener(|this, _, _, cx| {
                if this.export_panel.draft.format != ExportFormat::SilexZip {
                    this.export_panel.draft.format = ExportFormat::SilexZip;
                    cx.notify();
                }
            })),
        )
        .child(
            format_card(
                FormatCardProps {
                    id: "inst-export-fmt-mrpack",
                    title: "Modrinth".to_owned(),
                    ext_badge: ".mrpack",
                    desc: t!("versions.export_fmt_mrpack_desc").to_string(),
                    active: selected == ExportFormat::Mrpack,
                },
                mono,
                tokens,
            )
            .on_click(cx.listener(|this, _, _, cx| {
                if this.export_panel.draft.format != ExportFormat::Mrpack {
                    this.export_panel.draft.format = ExportFormat::Mrpack;
                    cx.notify();
                }
            })),
        )
}

fn format_card(
    props: FormatCardProps,
    mono: gpui_kit::SharedString,
    tokens: ThemeTokens,
) -> gpui_kit::Stateful<gpui_kit::Div> {
    let FormatCardProps {
        id,
        title,
        ext_badge,
        desc,
        active,
    } = props;
    div()
        .id(id)
        .flex_1()
        .p(px(8.0))
        .rounded(px(10.0))
        .cursor_pointer()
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
        .when(!active, |card| {
            card.hover(move |s| s.bg(tokens.surface_item).border_color(tokens.border_strong))
        })
        .flex()
        .flex_col()
        .gap(px(3.0))
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .gap(px(8.0))
                .child(
                    div()
                        .text_size(px(13.5))
                        .font_weight(FontWeight::BOLD)
                        .text_color(if active {
                            tokens.text_strong
                        } else {
                            tokens.text_primary
                        })
                        .child(title),
                )
                .child(
                    div()
                        .px(px(7.0))
                        .py(px(1.5))
                        .rounded_full()
                        .bg(if active {
                            tokens.accent.opacity(0.18)
                        } else {
                            tokens.surface_item
                        })
                        .font_family(mono)
                        .text_size(px(11.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(if active {
                            tokens.accent
                        } else {
                            tokens.text_muted
                        })
                        .child(ext_badge),
                ),
        )
        .child(
            div()
                .text_size(px(11.5))
                .text_color(tokens.text_muted)
                .child(desc),
        )
}

fn section_title(text: String, tokens: ThemeTokens) -> gpui_kit::Div {
    div()
        .text_size(px(14.0))
        .font_weight(FontWeight::BOLD)
        .text_color(tokens.text_strong)
        .child(text)
}

fn field_label(text: String, tokens: ThemeTokens) -> gpui_kit::Div {
    div()
        .text_size(px(12.5))
        .font_weight(FontWeight::MEDIUM)
        .text_color(tokens.text_secondary)
        .child(text)
}

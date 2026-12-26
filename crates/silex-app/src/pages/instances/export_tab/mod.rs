//! 实例详情页「导出」标签视图（双卡片闭环结构：左统一配置卡 + 右打包清单与导出操作卡）。

mod include_card;

use gpui_kit::assets::IconName;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::button::Button;
use gpui_kit::component::input::Input;
use gpui_kit::component::switch::Switch;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{Context, FontWeight, IntoElement, ParentElement, Styled, div, px};
use rust_i18n::t;
use silex_content::modpack::MrpackExportReport;
use silex_core::instance::{InstanceRecord, LoaderKind};

use crate::components::{InlineHint, Tone};
use crate::pages::instances::InstancesPage;
use crate::state::AppState;
use crate::state::downloads::community::format_file_size;
use crate::state::instances::helpers::build_export_filename;
use crate::state::instances::resources::ResourceFilterKind;
use crate::state::instances::resources::helpers::count_by_filter;
use crate::theme::{LayoutTokens, SilexTheme, ThemeTokens};

/// 渲染双栏闭环 `.mrpack` 整合包导出页（左：统一配置卡片；右：打包清单与导出操作卡片）。
pub(crate) fn render_export_tab(
    page: &InstancesPage,
    inst: &InstanceRecord,
    cx: &mut Context<InstancesPage>,
) -> impl IntoElement {
    let tokens = SilexTheme::tokens(cx);
    let counts = {
        let res = cx.global::<AppState>().resources.read(cx);
        include_card::ExportContentCounts {
            mods: count_by_filter(&res.items, ResourceFilterKind::Mod),
            disabled_mods: res
                .items
                .iter()
                .filter(|v| {
                    matches!(v.reference.kind, silex_content::store::ResourceKind::Mod)
                        && !v.reference.enabled
                })
                .count(),
            resourcepacks: count_by_filter(&res.items, ResourceFilterKind::ResourcePack),
            shaderpacks: count_by_filter(&res.items, ResourceFilterKind::ShaderPack),
        }
    };
    let (exporting, last_report) = {
        let v = cx.global::<AppState>().instances.read(cx);
        (v.exporting, v.last_export_report.clone())
    };
    let version_raw = page.export_version_input.read(cx).value().to_string();
    let preview_name = build_export_filename(&inst.manifest.id, &version_raw);
    let is_standalone_optifine = inst.manifest.loader.kind == LoaderKind::OptiFine;

    div()
        .w_full()
        .flex()
        .flex_row()
        .items_stretch()
        .gap(px(18.0))
        .child(render_left_config_card(
            page,
            is_standalone_optifine,
            last_report.as_ref(),
            cx,
        ))
        .child(include_card::render_include_card(
            page,
            inst.manifest.id.clone(),
            preview_name,
            exporting,
            is_standalone_optifine,
            counts,
            tokens,
            cx,
        ))
}

fn render_left_config_card(
    page: &InstancesPage,
    is_standalone_optifine: bool,
    last_report: Option<&MrpackExportReport>,
    cx: &mut Context<InstancesPage>,
) -> impl IntoElement {
    let tokens = SilexTheme::tokens(cx);
    let mono = cx.theme().mono_font_family.clone();
    let resolve_online = page.export_draft.resolve_modrinth_online;

    div()
        .flex_1()
        .min_w_0()
        .p(px(16.0))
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
                .pb(px(12.0))
                .border_b_1()
                .border_color(tokens.border_subtle)
                .flex()
                .flex_col()
                .gap(px(8.0))
                .child(section_title(t!("versions.export_format").to_string(), tokens))
                .child(render_format_cards(mono, tokens)),
        )
        // 区块二：整合包元数据（名称 + 版本 3:1 同行，下方紧凑文本域）
        .child(
            div()
                .py(px(12.0))
                .border_b_1()
                .border_color(tokens.border_subtle)
                .flex()
                .flex_col()
                .gap(px(10.0))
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
                                .gap(px(5.0))
                                .child(field_label(t!("versions.export_name").to_string(), tokens))
                                .child(recessed_input(&page.export_name_input, tokens)),
                        )
                        .child(
                            div()
                                .w(px(136.0))
                                .flex_shrink_0()
                                .flex()
                                .flex_col()
                                .gap(px(5.0))
                                .child(field_label("版本".to_owned(), tokens))
                                .child(recessed_input(&page.export_version_input, tokens)),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(5.0))
                        .child(field_label("简介（可选）".to_owned(), tokens))
                        .child(
                            div()
                                .w_full()
                                .h(px(50.0))
                                .px(px(10.0))
                                .py(px(6.0))
                                .rounded(LayoutTokens::radius_sm())
                                .bg(tokens.surface_input)
                                .border_1()
                                .border_color(tokens.border_card)
                                .child(
                                    Input::new(&page.export_summary_input)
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
                .pt(px(12.0))
                .flex()
                .flex_col()
                .gap(px(8.0))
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
                                    this.export_draft.resolve_modrinth_online = *checked;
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
                .when_some(last_report, |col, report| {
                    col.child(render_last_export_banner(report))
                }),
        )
}

fn recessed_input(
    state: &gpui_kit::Entity<gpui_kit::component::input::InputState>,
    tokens: ThemeTokens,
) -> impl IntoElement {
    div()
        .w_full()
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

fn render_format_cards(mono: gpui_kit::SharedString, tokens: ThemeTokens) -> impl IntoElement {
    div()
        .w_full()
        .flex()
        .flex_row()
        .gap(px(12.0))
        .child(format_card(
            "Modrinth",
            ".mrpack",
            "轻量标准格式",
            true,
            mono.clone(),
            tokens,
        ))
        .child(format_card(
            "CurseForge",
            ".zip",
            "兼容传统整合包（敬请期待）",
            false,
            mono,
            tokens,
        ))
}

fn format_card(
    title: &'static str,
    ext_badge: &'static str,
    desc: &'static str,
    active: bool,
    mono: gpui_kit::SharedString,
    tokens: ThemeTokens,
) -> impl IntoElement {
    div()
        .flex_1()
        .p(px(10.0))
        .rounded(px(10.0))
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
        .when(!active, |card| card.opacity(0.6))
        .flex()
        .flex_col()
        .gap(px(5.0))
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

fn render_last_export_banner(report: &MrpackExportReport) -> impl IntoElement {
    let open_dir = report
        .output_path
        .parent()
        .map(std::path::Path::to_path_buf)
        .unwrap_or_else(|| report.output_path.clone());
    let summary = t!(
        "versions.export_last_result",
        remote = report.remote_file_count,
        overrides = report.override_file_count,
        size = format_file_size(report.archive_size_bytes)
    )
    .to_string();
    div()
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .gap(px(10.0))
        .child(div().flex_1().child(InlineHint::new(Tone::Success, summary)))
        .child(
            Button::new("inst-export-open-dir")
                .icon(IconName::FolderOpen)
                .label(t!("versions.export_open_dir").to_string())
                .on_click(move |_, _, _| AppState::open_folder(&open_dir)),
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

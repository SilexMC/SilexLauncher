//! 实例详情页「导出」标签视图（真实 `.mrpack` 导出与 CurseForge 敬请期待卡片）。

mod include_card;

use gpui_kit::assets::IconName;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::Disableable as _;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::Input;
use gpui_kit::component::switch::Switch;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Context, FontWeight, IntoElement, ParentElement, PathPromptOptions, Styled, div, px,
};
use rust_i18n::t;
use silex_content::modpack::{MrpackExportOptions, MrpackExportReport};
use silex_core::instance::{InstanceRecord, LoaderKind};

use crate::components::{InlineHint, SectionCard, StatusBadge, Tone};
use crate::pages::versions::VersionsPage;
use crate::state::versions::transfer as version_transfer;
use crate::state::{AppState, build_export_filename, format_file_size};
use crate::theme::{LayoutTokens, SilexTheme, ThemeTokens};

/// 渲染双栏 `.mrpack` 整合包导出页（左侧格式与元数据，右侧包含内容开关）。
pub(crate) fn render_export_tab(
    page: &VersionsPage,
    inst: &InstanceRecord,
    cx: &mut Context<VersionsPage>,
) -> impl IntoElement {
    let tokens = SilexTheme::tokens(cx);
    let content_count = cx.global::<AppState>().resources.read(cx).items.len();
    let (exporting, last_report) = {
        let v = cx.global::<AppState>().versions.read(cx);
        (v.exporting, v.last_export_report.clone())
    };
    let version_raw = page.export_version_input.read(cx).value().to_string();
    let preview_name = build_export_filename(&inst.manifest.id, &version_raw);
    let is_standalone_optifine = inst.manifest.loader.kind == LoaderKind::OptiFine;

    div()
        .w_full()
        .flex()
        .flex_row()
        .items_start()
        .gap(px(16.0))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(14.0))
                .child(render_format_cards(tokens))
                .child(render_metadata_card(
                    page,
                    inst,
                    &preview_name,
                    exporting,
                    is_standalone_optifine,
                    last_report.as_ref(),
                    cx,
                )),
        )
        .child(include_card::render_include_card(
            page,
            content_count,
            tokens,
            cx,
        ))
}

fn render_format_cards(tokens: ThemeTokens) -> impl IntoElement {
    div()
        .w_full()
        .flex()
        .flex_row()
        .gap(px(12.0))
        .child(format_card(
            "Modrinth (.mrpack)",
            t!("versions.export_recommended").to_string(),
            t!("versions.export_mrpack_desc").to_string(),
            true,
            tokens,
        ))
        .child(format_card(
            "CurseForge (.zip)",
            t!("versions.export_coming_soon").to_string(),
            t!("versions.export_curseforge_desc").to_string(),
            false,
            tokens,
        ))
}

fn format_card(
    title: &'static str,
    badge: String,
    desc: String,
    active: bool,
    tokens: ThemeTokens,
) -> impl IntoElement {
    div()
        .flex_1()
        .p(px(14.0))
        .rounded(LayoutTokens::radius_card())
        .bg(if active {
            tokens.accent_soft
        } else {
            tokens.surface_card
        })
        .border_1()
        .border_color(if active {
            tokens.accent
        } else {
            tokens.border_subtle
        })
        .when(!active, |card| card.opacity(0.68))
        .flex()
        .flex_col()
        .gap(px(6.0))
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .gap(px(8.0))
                .child(
                    div()
                        .text_size(px(14.0))
                        .font_weight(FontWeight::BOLD)
                        .text_color(if active {
                            tokens.text_strong
                        } else {
                            tokens.text_primary
                        })
                        .child(title),
                )
                .child(StatusBadge::new(badge).tone(if active {
                    Tone::Accent
                } else {
                    Tone::Neutral
                })),
        )
        .child(
            div()
                .text_size(px(12.0))
                .text_color(if active {
                    tokens.text_secondary
                } else {
                    tokens.text_muted
                })
                .child(desc),
        )
}

fn render_metadata_card(
    page: &VersionsPage,
    inst: &InstanceRecord,
    preview_name: &str,
    exporting: bool,
    is_standalone_optifine: bool,
    last_report: Option<&MrpackExportReport>,
    cx: &mut Context<VersionsPage>,
) -> impl IntoElement {
    let tokens = SilexTheme::tokens(cx);
    let mono = cx.theme().mono_font_family.clone();
    let export_id = inst.manifest.id.clone();
    let resolve_online = page.export_draft.resolve_modrinth_online;
    let file_name_for_save = preview_name.to_owned();

    SectionCard::new()
        .title(t!("versions.export_format").to_string())
        .subtitle(t!("versions.export_meta_subtitle").to_string())
        .child(
            div()
                .flex()
                .flex_row()
                .gap(px(12.0))
                .child(
                    div()
                        .flex_1()
                        .flex()
                        .flex_col()
                        .gap(px(6.0))
                        .child(meta_label(t!("versions.export_name").to_string(), tokens))
                        .child(Input::new(&page.export_name_input)),
                )
                .child(
                    div()
                        .w(px(160.0))
                        .flex()
                        .flex_col()
                        .gap(px(6.0))
                        .child(meta_label(
                            t!("versions.export_version").to_string(),
                            tokens,
                        ))
                        .child(Input::new(&page.export_version_input)),
                ),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(6.0))
                .child(meta_label(
                    t!("versions.export_summary").to_string(),
                    tokens,
                ))
                .child(Input::new(&page.export_summary_input)),
        )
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
                        .gap(px(2.0))
                        .child(
                            div()
                                .text_size(px(12.5))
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
        .child(
            div()
                .px(px(12.0))
                .py(px(10.0))
                .rounded(LayoutTokens::radius_sm())
                .bg(tokens.surface_item)
                .border_1()
                .border_color(tokens.border_subtle)
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .gap(px(10.0))
                .child(
                    div()
                        .text_size(px(12.0))
                        .text_color(tokens.text_muted)
                        .child(t!("versions.export_filename_preview").to_string()),
                )
                .child(
                    div()
                        .font_family(mono)
                        .text_size(px(12.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(tokens.text_strong)
                        .child(preview_name.to_owned()),
                ),
        )
        .when(is_standalone_optifine, |card| {
            card.child(InlineHint::new(
                Tone::Warning,
                t!("versions.export_optifine_unsupported").to_string(),
            ))
        })
        .when_some(last_report, render_last_export_banner)
        .child(
            div().flex().flex_row().justify_end().child(
                Button::new("inst-export-submit")
                    .primary()
                    .disabled(exporting || is_standalone_optifine)
                    .icon(IconName::Upload)
                    .label(if exporting {
                        t!("versions.exporting").to_string()
                    } else {
                        t!("versions.export_action").to_string()
                    })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        let pack_name = this.export_name_input.read(cx).value().to_string();
                        let ver_raw = this.export_version_input.read(cx).value().to_string();
                        let summary_raw = this.export_summary_input.read(cx).value().to_string();
                        let pack_version = if ver_raw.trim().is_empty() {
                            "1.0.0".to_owned()
                        } else {
                            ver_raw.trim().to_owned()
                        };
                        let options = MrpackExportOptions {
                            pack_name: Some(pack_name.trim().to_owned()).filter(|s| !s.is_empty()),
                            pack_version,
                            summary: Some(summary_raw.trim().to_owned()).filter(|s| !s.is_empty()),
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
                    })),
            ),
        )
}

fn render_last_export_banner(card: SectionCard, report: &MrpackExportReport) -> SectionCard {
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
    card.child(
        div()
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .gap(px(10.0))
            .child(
                div()
                    .flex_1()
                    .child(InlineHint::new(Tone::Success, summary)),
            )
            .child(
                Button::new("inst-export-open-dir")
                    .icon(IconName::FolderOpen)
                    .label(t!("versions.export_open_dir").to_string())
                    .on_click(move |_, _, _| AppState::open_folder(&open_dir)),
            ),
    )
}

fn meta_label(text: String, tokens: ThemeTokens) -> gpui_kit::Div {
    div()
        .text_size(px(12.0))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(tokens.text_strong)
        .child(text)
}

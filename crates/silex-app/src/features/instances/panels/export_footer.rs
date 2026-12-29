//! `.mrpack` 导出页右侧卡片底部输出文件预览与导出触发逻辑。

use gpui_kit::assets::IconName;
use gpui_kit::component::Icon;
use gpui_kit::component::button::Button;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Context, FontWeight, InteractiveElement, IntoElement, ParentElement, PathPromptOptions,
    SharedString, StatefulInteractiveElement, Styled, div, px,
};
use rust_i18n::t;
use silex_content::modpack::{MrpackExportOptions, MrpackExportReport};

use crate::app::AppState;
use crate::features::instances::InstancesPage;
use crate::features::instances::core::transfer as version_transfer;
use crate::ui::format::format_file_size;
use crate::ui::theme::{LayoutTokens, ThemeTokens};
use crate::ui::widgets::{InlineHint, Tone};

/// 渲染最近一次 `.mrpack` 导出的结果提示横幅与打开目录按钮。
pub(super) fn render_last_export_banner(report: &MrpackExportReport) -> impl IntoElement {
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
        )
}

/// 读取当前导出表单选项、弹出目标目录选择器并派发 `.mrpack` 导出任务。
fn trigger_mrpack_export(
    page: &InstancesPage,
    export_id: String,
    file_name: String,
    cx: &mut Context<InstancesPage>,
) {
    let pack_name = page.export_panel.name_input.read(cx).value().to_string();
    let ver_raw = page.export_panel.version_input.read(cx).value().to_string();
    let summary_raw = page.export_panel.summary_input.read(cx).value().to_string();
    let pack_version = if ver_raw.trim().is_empty() {
        "1.0.0".to_owned()
    } else {
        ver_raw.trim().to_owned()
    };
    let options = MrpackExportOptions {
        pack_name: Some(pack_name.trim().to_owned()).filter(|s| !s.is_empty()),
        pack_version,
        summary: Some(summary_raw.trim().to_owned()).filter(|s| !s.is_empty()),
        include: page.export_panel.draft.include.clone(),
        resolve_modrinth_online: page.export_panel.draft.resolve_modrinth_online,
    };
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
                version_transfer::export_instance_mrpack(cx, export_id, out_path, options);
            });
        }
    })
    .detach();
}

/// 渲染导出清单卡片底部输出文件名预览与提交按钮。
pub(super) fn render_export_footer(
    export_id: String,
    file_name_for_save: String,
    exporting: bool,
    is_standalone_optifine: bool,
    mono: SharedString,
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
                        .child(t!("versions.export_output_file").to_string()),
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
                            trigger_mrpack_export(
                                this,
                                export_id.clone(),
                                file_name_for_save.clone(),
                                cx,
                            );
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
                    t!("versions.export_submit").to_string()
                }),
        )
}

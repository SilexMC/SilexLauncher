//! 实例设置页「基本信息」卡片（右侧等高卡：图标更换、内置图标选择、实例名称与元信息摘要）。

use gpui_kit::assets::IconName;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::Icon;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, Context, InteractiveElement, IntoElement, ParentElement, PathPromptOptions, SharedString,
    StatefulInteractiveElement, Styled, div, px,
};
use rust_i18n::t;
use silex_core::instance::InstanceRecord;

use crate::features::instances::core::loader_badge_label;
use crate::features::instances::core::transfer as version_transfer;
use crate::features::instances::settings_tab::{field_label, settings_card};
use crate::features::instances::{InstanceStoreGlobal, InstancesPage, render_instance_avatar};
use crate::ui::theme::{SilexTheme, ThemeTokens};
use crate::ui::widgets::recessed_input;
use crate::ui::widgets::{PixelBlock, PixelBlockKind};

/// 读取当前正在编辑的实例稳定 ID。
fn editing_instance_id(cx: &App) -> Option<String> {
    InstanceStoreGlobal::entity(cx)
        .read(cx)
        .editing_instance()
        .map(|i| i.manifest.id.clone())
}

/// 打开系统文件选择器并异步更新当前编辑实例的自定义图标。
fn open_icon_picker(cx: &mut App) {
    let Some(id) = editing_instance_id(cx) else {
        return;
    };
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
}

/// 右侧卡片：「基本信息」（图标更换 + 默认图标选择 + 实例名称 + 实例元信息摘要，撑满右栏与左栏等高）。
pub(crate) fn render_basic_info_card(
    page: &InstancesPage,
    inst: &InstanceRecord,
    cx: &mut Context<InstancesPage>,
) -> impl IntoElement {
    let tokens = SilexTheme::tokens(cx);
    let mono = cx.theme().mono_font_family.clone();
    let has_custom = inst.manifest.icon_path.is_some();
    let current_builtin = inst
        .manifest
        .icon_path
        .as_deref()
        .and_then(PixelBlockKind::from_builtin_path)
        .unwrap_or_else(|| {
            if inst.manifest.icon_path.is_none() {
                PixelBlockKind::from_seed(&inst.manifest.id)
            } else {
                // 自定义图片时不高亮任何内置图标
                PixelBlockKind::Grass
            }
        });
    let using_custom_file = inst.manifest.icon_path.as_deref().is_some_and(|p| {
        PixelBlockKind::from_builtin_path(p).is_none() && !p.as_os_str().is_empty()
    });
    let inst_id = SharedString::new(&inst.manifest.id);
    let loader_text = loader_badge_label(&inst.manifest.loader)
        .unwrap_or_else(|| t!("versions.loader_vanilla").to_string());

    settings_card(t!("versions.settings_basic_info").to_string(), tokens)
        .flex_1()
        .min_h_0()
        .overflow_hidden()
        .child(
            div()
                .pt(px(12.0))
                .flex_1()
                .min_h_0()
                .flex()
                .flex_col()
                .justify_between()
                .gap(px(10.0))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(12.0))
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(12.0))
                                .child(
                                    div()
                                        .id("inst-icon-preview-pick")
                                        .group("inst-icon-box")
                                        .relative()
                                        .size(px(60.0))
                                        .flex_shrink_0()
                                        .rounded(px(11.0))
                                        .overflow_hidden()
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .cursor_pointer()
                                        .hover(move |s| s.opacity(0.96))
                                        .on_click(|_, _, cx| open_icon_picker(cx))
                                        .child(render_instance_avatar(inst, 60.0, 11.0))
                                        .child(
                                            div()
                                                .absolute()
                                                .inset_0()
                                                .rounded(px(11.0))
                                                .bg(tokens.surface_scrim)
                                                .opacity(0.0)
                                                .group_hover("inst-icon-box", |s| s.opacity(1.0))
                                                .flex()
                                                .items_center()
                                                .justify_center()
                                                .child(
                                                    Icon::new(IconName::Upload)
                                                        .size(px(15.0))
                                                        .text_color(tokens.text_strong),
                                                ),
                                        ),
                                )
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .flex()
                                        .flex_col()
                                        .gap(px(5.0))
                                        .child(field_label(
                                            t!("downloads.instance_name").to_string(),
                                            tokens,
                                        ))
                                        .child(
                                            recessed_input(
                                                &page.settings.rename_input,
                                                32.0,
                                                tokens,
                                            )
                                            .w_full(),
                                        )
                                        .child(
                                            div()
                                                .flex()
                                                .flex_row()
                                                .items_center()
                                                .gap(px(6.0))
                                                .text_size(px(11.5))
                                                .text_color(tokens.text_muted)
                                                .child(
                                                    div()
                                                        .id("inst-icon-change-link")
                                                        .cursor_pointer()
                                                        .hover(move |s| {
                                                            s.text_color(tokens.accent)
                                                        })
                                                        .on_click(|_, _, cx| {
                                                            open_icon_picker(cx);
                                                        })
                                                        .child(
                                                            t!("versions.icon_change").to_string(),
                                                        ),
                                                )
                                                .child("·")
                                                .child(
                                                    div()
                                                        .id("inst-icon-reset-link")
                                                        .when(has_custom, |el| {
                                                            el.cursor_pointer()
                                                                .hover(move |s| {
                                                                    s.text_color(
                                                                        tokens.text_primary,
                                                                    )
                                                                })
                                                                .on_click(|_, _, cx| {
                                                                    if let Some(id) =
                                                                        editing_instance_id(cx)
                                                                    {
                                                                        version_transfer::clear_instance_icon(
                                                                            cx, id,
                                                                        );
                                                                    }
                                                                })
                                                        })
                                                        .when(!has_custom, |el| el.opacity(0.45))
                                                        .child(
                                                            t!("versions.icon_reset").to_string(),
                                                        ),
                                                ),
                                        ),
                                ),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap(px(6.0))
                                .child(field_label(
                                    t!("versions.icon_default_presets").to_string(),
                                    tokens,
                                ))
                                .child(
                                    div().flex().flex_row().flex_wrap().gap(px(7.0)).children(
                                        PixelBlockKind::ALL.into_iter().enumerate().map(
                                            |(idx, kind)| {
                                                let selected =
                                                    !using_custom_file && current_builtin == kind;
                                                div()
                                                    .id(("inst-builtin-icon", idx))
                                                    .p(px(3.0))
                                                    .rounded(px(8.0))
                                                    .border_2()
                                                    .border_color(if selected {
                                                        tokens.accent
                                                    } else {
                                                        tokens.border_subtle
                                                    })
                                                    .cursor_pointer()
                                                    .hover(move |s| {
                                                        s.border_color(if selected {
                                                            tokens.accent
                                                        } else {
                                                            tokens.border_strong
                                                        })
                                                    })
                                                    .on_click(move |_, _, cx| {
                                                        if let Some(id) = editing_instance_id(cx) {
                                                            version_transfer::set_instance_builtin_icon(
                                                                cx, id, kind,
                                                            );
                                                        }
                                                    })
                                                    .child(
                                                        PixelBlock::new(kind, 26.0)
                                                            .rounded(px(5.0)),
                                                    )
                                            },
                                        ),
                                    ),
                                ),
                        ),
                )
                .child(
                    div()
                        .pt(px(10.0))
                        .border_t_1()
                        .border_color(tokens.border_subtle)
                        .flex()
                        .flex_col()
                        .gap(px(6.0))
                        .child(meta_kv_row(
                            t!("versions.settings_mc_version").to_string(),
                            format!("MC {}", inst.manifest.mc_version),
                            mono.clone(),
                            tokens,
                        ))
                        .child(meta_kv_row(
                            t!("versions.settings_mod_loader").to_string(),
                            loader_text,
                            mono.clone(),
                            tokens,
                        ))
                        .child(meta_kv_row(
                            t!("versions.settings_instance_id").to_string(),
                            inst_id,
                            mono,
                            tokens,
                        )),
                ),
        )
}

fn meta_kv_row(
    key: String,
    val: impl Into<SharedString>,
    mono: SharedString,
    tokens: ThemeTokens,
) -> impl IntoElement {
    let val = val.into();
    div()
        .w_full()
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .gap(px(8.0))
        .child(
            div()
                .text_size(px(12.0))
                .text_color(tokens.text_muted)
                .child(key),
        )
        .child(
            div()
                .font_family(mono)
                .text_size(px(12.0))
                .text_color(tokens.text_primary)
                .child(val),
        )
}

//! 实例设置页「运行环境（Java）」分组卡片（标准分段控制器：跟随全局 / 自定义路径）。

use gpui_kit::component::ActiveTheme as _;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Context, FontWeight, InteractiveElement, IntoElement, ParentElement, PathPromptOptions,
    StatefulInteractiveElement, Styled, div, px,
};
use rust_i18n::t;

use crate::features::instances::settings_tab::{preset_chip, settings_card};
use crate::features::instances::{InstanceStoreGlobal, InstancesPage};
use crate::ui::theme::{LayoutTokens, SilexTheme, ThemeTokens};

/// 左上卡片：「运行环境（Java）」（标准分段控制器 + 继承信息只读框 / 自定义路径展开区）。
pub(crate) fn render_java_card(
    page: &InstancesPage,
    cx: &mut Context<InstancesPage>,
) -> impl IntoElement {
    let tokens = SilexTheme::tokens(cx);
    let mono = cx.theme().mono_font_family.clone();
    let manual = page.settings.draft.manual_java;

    let body = if !manual {
        let inherited_text = InstanceStoreGlobal::entity(cx)
            .read(cx)
            .javas
            .iter()
            .max_by_key(|j| j.major_version)
            .map(|j| {
                t!(
                    "versions.java_inherited_detected",
                    major = j.major_version,
                    version = j.raw_version.as_str()
                )
                .to_string()
            })
            .unwrap_or_else(|| t!("versions.java_inherited_auto").to_string());
        div()
            .w_full()
            .px(px(12.0))
            .py(px(8.0))
            .rounded(LayoutTokens::radius_sm())
            .bg(tokens.surface_input)
            .border_1()
            .border_color(tokens.border_subtle)
            .font_family(mono)
            .text_size(px(11.5))
            .text_color(tokens.text_secondary)
            .overflow_hidden()
            .whitespace_nowrap()
            .child(inherited_text)
            .into_any_element()
    } else {
        render_custom_java_picker(page, mono, tokens, cx).into_any_element()
    };

    settings_card(t!("versions.java_section_title").to_string(), tokens)
        .flex_1()
        .min_h_0()
        .overflow_hidden()
        .child(
            div()
                .pt(px(10.0))
                .flex_1()
                .min_h_0()
                .flex()
                .flex_col()
                .gap(px(8.0))
                .child(render_java_segmented_control(manual, tokens, cx))
                .child(body),
        )
}

fn render_java_segmented_control(
    manual: bool,
    tokens: ThemeTokens,
    cx: &mut Context<InstancesPage>,
) -> impl IntoElement {
    let modes = [
        (
            "inst-java-global",
            false,
            t!("versions.java_follow_global").to_string(),
        ),
        (
            "inst-java-manual",
            true,
            t!("versions.java_custom").to_string(),
        ),
    ];

    div()
        .self_start()
        .p(px(3.0))
        .rounded(LayoutTokens::radius_sm())
        .bg(tokens.surface_pill_track)
        .border_1()
        .border_color(tokens.border_subtle)
        .flex()
        .flex_row()
        .items_center()
        .gap(px(2.0))
        .children(modes.into_iter().map(|(id, is_manual, label)| {
            let active = manual == is_manual;
            div()
                .id(id)
                .h(px(26.0))
                .px(px(13.0))
                .rounded(LayoutTokens::radius_xs())
                .when(active, |el| {
                    el.bg(tokens.surface_card_elevated)
                        .border_1()
                        .border_color(tokens.border_card)
                })
                .flex()
                .items_center()
                .text_size(px(12.0))
                .font_weight(if active {
                    FontWeight::SEMIBOLD
                } else {
                    FontWeight::MEDIUM
                })
                .text_color(if active {
                    tokens.text_strong
                } else {
                    tokens.text_secondary
                })
                .cursor_pointer()
                .when(!active, |el| {
                    el.hover(move |s| s.text_color(tokens.text_primary))
                })
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.settings.draft.manual_java = is_manual;
                    cx.notify();
                }))
                .child(label)
        }))
}

fn render_custom_java_picker(
    page: &InstancesPage,
    mono: gpui_kit::SharedString,
    tokens: ThemeTokens,
    cx: &mut Context<InstancesPage>,
) -> impl IntoElement {
    let selected_path = page.settings.draft.java_path.as_deref();
    let path_text = selected_path
        .map(|p| p.display().to_string())
        .unwrap_or_else(|| t!("versions.java_not_selected").to_string());
    let java_chips: Vec<(usize, String, bool)> = InstanceStoreGlobal::entity(cx)
        .read(cx)
        .javas
        .iter()
        .enumerate()
        .map(|(idx, java)| {
            let active = selected_path == Some(java.executable.as_path());
            let text = format!("Java {} ({})", java.major_version, java.raw_version);
            (idx, text, active)
        })
        .collect();

    div()
        .flex()
        .flex_col()
        .gap(px(8.0))
        .child(
            div()
                .w_full()
                .h(px(34.0))
                .pl(px(10.0))
                .pr(px(4.0))
                .rounded(LayoutTokens::radius_sm())
                .bg(tokens.surface_input)
                .border_1()
                .border_color(tokens.border_card)
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .gap(px(8.0))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .font_family(mono)
                        .text_size(px(11.5))
                        .text_color(if selected_path.is_some() {
                            tokens.text_primary
                        } else {
                            tokens.text_muted
                        })
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .child(path_text),
                )
                .child(
                    div()
                        .id("inst-java-browse")
                        .flex_shrink_0()
                        .h(px(26.0))
                        .px(px(10.0))
                        .rounded(LayoutTokens::radius_xs())
                        .bg(tokens.surface_item)
                        .border_1()
                        .border_color(tokens.border_subtle)
                        .flex()
                        .items_center()
                        .text_size(px(11.5))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(tokens.text_primary)
                        .cursor_pointer()
                        .hover(move |s| s.bg(tokens.surface_item_hover))
                        .on_click(cx.listener(|_, _, _, cx| {
                            let receiver = cx.prompt_for_paths(PathPromptOptions {
                                files: true,
                                directories: false,
                                multiple: false,
                                prompt: None,
                            });
                            cx.spawn(async move |weak, cx| {
                                if let Ok(Ok(Some(paths))) = receiver.await
                                    && let Some(file) = paths.into_iter().next()
                                {
                                    drop(weak.update(cx, |this, cx| {
                                        this.settings.draft.manual_java = true;
                                        this.settings.draft.java_path = Some(file);
                                        cx.notify();
                                    }));
                                }
                            })
                            .detach();
                        }))
                        .child(t!("versions.browse_java").to_string()),
                ),
        )
        .when(!java_chips.is_empty(), |col| {
            col.child(
                div()
                    .w_full()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .gap(px(6.0))
                    .overflow_hidden()
                    .children(java_chips.into_iter().map(|(idx, text, active)| {
                        preset_chip(("inst-java-pick", idx), text, active, tokens).on_click(
                            cx.listener(move |this, _, _, cx| {
                                let path = InstanceStoreGlobal::entity(cx)
                                    .read(cx)
                                    .javas
                                    .get(idx)
                                    .map(|j| j.executable.clone());
                                if let Some(path) = path {
                                    this.settings.draft.java_path = Some(path);
                                    cx.notify();
                                }
                            }),
                        )
                    })),
            )
        })
}

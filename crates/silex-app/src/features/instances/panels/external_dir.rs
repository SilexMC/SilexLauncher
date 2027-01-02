//! 外部 `.minecraft` / PCL / HMCL 目录极简导入视图（面向全量自动迁移设计）。

use gpui_kit::assets::IconName;
use gpui_kit::component::Disableable as _;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::Input;
use gpui_kit::{
    Context, IntoElement, ParentElement, PathPromptOptions, StatefulInteractiveElement, Styled,
    div, px,
};
use rust_i18n::t;

use crate::app::{AppState, ToastKind};
use crate::features::instances::InstancesPage;
use crate::features::instances::core::helpers::infer_dir_display_name;
use crate::features::instances::panels::import_panel::render_picker_button;
use crate::ui::theme::SilexTheme;

/// 渲染外部游戏目录极简导入表单（选目录 + 可选实例名称 + 全量迁移入口）。
pub(super) fn render_external_dir_form(
    page: &InstancesPage,
    importing: bool,
    cx: &mut Context<InstancesPage>,
) -> impl IntoElement {
    let tokens = SilexTheme::tokens(cx);
    let selected_dir = page
        .import_panel
        .draft
        .source_path
        .as_deref()
        .map(infer_dir_display_name);

    div()
        .flex_1()
        .flex()
        .flex_col()
        .justify_between()
        .gap(px(16.0))
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(12.0))
                .child(
                    render_picker_button(
                        "inst-import-browse-dir",
                        t!("versions.import_pick_dir").to_string(),
                        selected_dir,
                        tokens,
                    )
                    .on_click(cx.listener(|_, _, window, cx| {
                        let receiver = cx.prompt_for_paths(PathPromptOptions {
                            files: false,
                            directories: true,
                            multiple: false,
                            prompt: None,
                        });
                        let window_handle = window.window_handle();
                        cx.spawn(async move |weak, cx| {
                            if let Ok(Ok(Some(paths))) = receiver.await
                                && let Some(dir) = paths.into_iter().next()
                            {
                                drop(window_handle.update(cx, |_, window, cx| {
                                    drop(weak.update(cx, |this, cx| {
                                        let cur_name = this
                                            .import_panel
                                            .name_input
                                            .read(cx)
                                            .value()
                                            .to_string();
                                        if cur_name.trim().is_empty() {
                                            let inferred = infer_dir_display_name(&dir);
                                            this.import_panel.name_input.update(cx, |s, cx| {
                                                s.set_value(inferred, window, cx);
                                            });
                                        }
                                        this.import_panel.draft.source_path = Some(dir);
                                        cx.notify();
                                    }));
                                }));
                            }
                        })
                        .detach();
                    })),
                )
                .child(Input::new(&page.import_panel.name_input)),
        )
        .child(
            Button::new("inst-import-dir-submit")
                .w_full()
                .h(px(36.0))
                .primary()
                .disabled(importing)
                .icon(IconName::Upload)
                .label(if importing {
                    t!("versions.importing").to_string()
                } else {
                    t!("versions.import_external_action").to_string()
                })
                .on_click(cx.listener(|this, _, _, cx| {
                    if this.import_panel.draft.source_path.is_none() {
                        AppState::push_toast(
                            cx,
                            ToastKind::Warning,
                            t!("versions.import_dir_required").to_string(),
                        );
                        return;
                    }
                    AppState::push_toast(
                        cx,
                        ToastKind::Info,
                        t!("versions.import_external_pending").to_string(),
                    );
                })),
        )
}

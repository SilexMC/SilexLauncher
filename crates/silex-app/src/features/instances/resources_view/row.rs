//! 单个实例资源表格行渲染（项目列、版本与更新列、启停与移除操作列）。

use gpui_kit::assets::IconName;
use gpui_kit::component::Icon;
use gpui_kit::component::switch::Switch;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, FontWeight, InteractiveElement, IntoElement, ParentElement, SharedString,
    StatefulInteractiveElement, Styled, div, px,
};
use rust_i18n::t;
use silex_content::store::InstanceResourceView;
use silex_core::instance::LoaderKind;

pub(super) use super::icon::ResourceRowSnapshot;
use super::icon::render_resource_icon;

use crate::features::instances::ResourcesStoreGlobal;
use crate::features::instances::resources::actions as res_actions;
use crate::features::instances::resources::maintenance as res_maintenance;
use crate::features::instances::resources::version_switch as switch_actions;
use crate::ui::theme::{LayoutTokens, ThemeTokens};

/// 实例资源列表行渲染共享的只读上下文。
pub(super) struct ResourceRowListCtx {
    pub(super) instance_id: SharedString,
    pub(super) mc_version: SharedString,
    pub(super) loader_kind: LoaderKind,
    pub(super) any_updating: bool,
    pub(super) tokens: ThemeTokens,
}

/// 单条实例资源行的渲染数据。
pub(super) struct ResourceRowItem {
    pub(super) idx: usize,
    pub(super) is_last: bool,
    pub(super) row: ResourceRowSnapshot,
    pub(super) is_updating_this: bool,
}

/// 版本与更新列渲染所需的单行属性。
struct VersionColumnProps {
    idx: usize,
    version_text: String,
    version_subtitle: Option<String>,
    enabled: bool,
    has_update: bool,
    is_updating_this: bool,
    relative_path: SharedString,
}

/// 仅在点击回调中按相对路径回表克隆资源视图，避免渲染热路径深拷贝。
fn find_resource_view(cx: &App, rel_path: &str) -> Option<InstanceResourceView> {
    ResourcesStoreGlobal::entity(cx)
        .read(cx)
        .active
        .items
        .iter()
        .find(|v| v.reference.relative_path == rel_path)
        .cloned()
}

/// 渲染单条实例资源表格行（严格对齐设计原型三列布局：项目 | 版本 | 操作）。
pub(super) fn render_content_row(
    item: ResourceRowItem,
    ctx: &ResourceRowListCtx,
) -> impl IntoElement {
    let tokens = ctx.tokens;
    let ResourceRowItem {
        idx,
        is_last,
        row,
        is_updating_this,
    } = item;
    let ResourceRowSnapshot {
        kind,
        enabled,
        relative_path,
        primary_title,
        project_subtitle,
        version_text,
        version_subtitle,
        icon,
        has_update,
    } = row;
    let rel_for_jump = relative_path.clone();
    let rel_for_version = relative_path.clone();

    let project_col = div()
        .flex_1()
        .min_w_0()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(12.0))
        .child(render_resource_icon(icon, kind, enabled, tokens))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(2.0))
                .child(
                    div()
                        .id(("inst-content-title", idx))
                        .self_start()
                        .max_w_full()
                        .text_size(px(13.5))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(if enabled {
                            tokens.text_strong
                        } else {
                            tokens.text_muted
                        })
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .cursor_pointer()
                        .hover(move |s| s.text_color(tokens.accent))
                        .on_click(move |_, _, cx| {
                            if let Some(view) = find_resource_view(cx, rel_for_jump.as_ref()) {
                                switch_actions::open_resource_in_downloads(cx, view);
                            }
                        })
                        .child(primary_title),
                )
                .when_some(project_subtitle, |col, subtitle| {
                    col.child(
                        div()
                            .text_size(px(12.0))
                            .text_color(tokens.text_muted)
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .child(subtitle),
                    )
                }),
        );

    let version_col = render_version_column(
        VersionColumnProps {
            idx,
            version_text,
            version_subtitle,
            enabled,
            has_update,
            is_updating_this,
            relative_path: rel_for_version,
        },
        ctx,
    );

    let actions_col =
        render_content_actions(idx, relative_path, enabled, ctx.instance_id.clone(), tokens);

    div()
        .id(("inst-content-row", idx))
        .w_full()
        .px(px(16.0))
        .py(px(12.0))
        .when(!is_last, |el| {
            el.border_b_1().border_color(tokens.border_subtle)
        })
        .when(is_last, |el| el.rounded_b(LayoutTokens::radius_card()))
        .flex()
        .flex_row()
        .items_center()
        .gap(px(12.0))
        .hover(move |s| s.bg(tokens.surface_item_hover))
        .child(project_col)
        .child(version_col)
        .child(actions_col)
}

fn render_version_column(props: VersionColumnProps, ctx: &ResourceRowListCtx) -> impl IntoElement {
    let tokens = ctx.tokens;
    let instance_id = ctx.instance_id.clone();
    let loader_kind = ctx.loader_kind;
    let VersionColumnProps {
        idx,
        version_text,
        version_subtitle,
        enabled,
        has_update,
        is_updating_this,
        relative_path,
    } = props;
    let status_icon = if has_update {
        let can_click = !ctx.any_updating && !is_updating_this;
        div()
            .id(("inst-content-upd", idx))
            .size(px(28.0))
            .flex_shrink_0()
            .rounded_full()
            .flex()
            .items_center()
            .justify_center()
            .when(can_click, |el| {
                el.cursor_pointer()
                    .hover(move |s| s.bg(tokens.accent_soft))
                    .on_click(move |_, _, cx| {
                        // 仅在点击时按相对路径查找并克隆更新候选
                        let cand = ResourcesStoreGlobal::entity(cx)
                            .read(cx)
                            .updates
                            .candidates
                            .iter()
                            .find(|c| c.reference.relative_path == relative_path.as_ref())
                            .cloned();
                        if let Some(cand) = cand {
                            res_maintenance::apply_single_update(cx, instance_id.to_string(), cand);
                        }
                    })
            })
            .child(
                Icon::new(if is_updating_this {
                    IconName::RefreshCw
                } else {
                    IconName::Download
                })
                .size(px(15.0))
                .text_color(tokens.accent),
            )
            .into_any_element()
    } else {
        let mc_version = ctx.mc_version.clone();
        div()
            .id(("inst-content-switch-ver", idx))
            .size(px(28.0))
            .flex_shrink_0()
            .rounded_full()
            .flex()
            .items_center()
            .justify_center()
            .text_color(tokens.text_muted)
            .cursor_pointer()
            .hover(move |s| s.bg(tokens.surface_item).text_color(tokens.text_primary))
            .on_click(move |_, _, cx| {
                if let Some(view) = find_resource_view(cx, relative_path.as_ref()) {
                    switch_actions::open_version_switch_modal(
                        cx,
                        instance_id.to_string(),
                        mc_version.to_string(),
                        loader_kind,
                        view,
                    );
                }
            })
            .child(Icon::new(IconName::ArrowLeftRight).size(px(14.0)))
            .into_any_element()
    };

    div()
        .w(px(340.0))
        .flex_shrink_0()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(10.0))
        .child(status_icon)
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(2.0))
                .child(
                    div()
                        .text_size(px(13.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(if enabled {
                            tokens.text_strong
                        } else {
                            tokens.text_muted
                        })
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .child(version_text),
                )
                .when_some(version_subtitle, |col, subtitle| {
                    col.child(
                        div()
                            .text_size(px(11.5))
                            .text_color(tokens.text_muted)
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .child(subtitle),
                    )
                }),
        )
}

/// 渲染资源行右侧操作区（启用开关与极简垃圾桶按钮）。
fn render_content_actions(
    idx: usize,
    relative_path: SharedString,
    enabled: bool,
    instance_id: SharedString,
    tokens: ThemeTokens,
) -> impl IntoElement {
    let toggle_rel = relative_path.clone();
    let toggle_inst = instance_id.clone();
    let target_enabled = !enabled;
    let remove_rel = relative_path;
    let remove_inst = instance_id;

    div()
        .w(px(84.0))
        .flex_shrink_0()
        .flex()
        .flex_row()
        .items_center()
        .justify_end()
        .gap(px(10.0))
        .child(
            Switch::new(("inst-content-toggle", idx))
                .checked(enabled)
                .accessibility_label(if enabled {
                    t!("versions.enabled").to_string()
                } else {
                    t!("versions.disabled").to_string()
                })
                .on_change(move |_, _, cx| {
                    res_actions::toggle_resource_enabled(
                        cx,
                        toggle_inst.to_string(),
                        toggle_rel.to_string(),
                        target_enabled,
                    );
                }),
        )
        .child(
            div()
                .id(("inst-content-del", idx))
                .size(px(28.0))
                .rounded(LayoutTokens::radius_xs())
                .flex()
                .items_center()
                .justify_center()
                .text_color(tokens.text_muted)
                .cursor_pointer()
                .hover(move |s| {
                    s.bg(tokens.status_danger_bg)
                        .text_color(tokens.status_danger)
                })
                .on_click(move |_, _, cx| {
                    res_actions::remove_resource(
                        cx,
                        remove_inst.to_string(),
                        remove_rel.to_string(),
                    );
                })
                .child(Icon::new(IconName::Trash).size(px(14.0))),
        )
}

//! 单个实例资源表格行渲染（项目列、版本与更新列、启停与移除操作列）。

use gpui_kit::assets::IconName;
use gpui_kit::component::Icon;
use gpui_kit::component::switch::Switch;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    FontWeight, InteractiveElement, IntoElement, ObjectFit, ParentElement,
    StatefulInteractiveElement, Styled, StyledImage as _, div, img, px,
};
use rust_i18n::t;
use silex_content::modrinth::ResourceUpdateCandidate;
use silex_content::store::{InstanceResourceView, ResourceKind};
use silex_core::instance::LoaderKind;

use crate::features::instances::resources::actions as res_actions;
use crate::features::instances::resources::helpers::{
    format_authors_summary, resource_display_name, resource_file_name,
};
use crate::features::instances::resources::maintenance as res_maintenance;
use crate::features::instances::resources::version_switch as switch_actions;
use crate::state::downloads::community::icons::CachedIcon;
use crate::ui::theme::{LayoutTokens, ThemeTokens};

/// 根据资源类别返回对应的回退图标。
pub(super) fn kind_icon(kind: ResourceKind) -> IconName {
    match kind {
        ResourceKind::Mod => IconName::Puzzle,
        ResourceKind::ResourcePack => IconName::Palette,
        ResourceKind::ShaderPack => IconName::Sparkles,
        _ => IconName::Box,
    }
}

/// 根据资源类别返回双语短标签。
pub(super) fn kind_label(kind: ResourceKind) -> String {
    match kind {
        ResourceKind::Mod => t!("versions.filter_mods").to_string(),
        ResourceKind::ResourcePack => t!("versions.filter_resourcepacks").to_string(),
        ResourceKind::ShaderPack => t!("versions.filter_shaders").to_string(),
        _ => t!("versions.filter_all").to_string(),
    }
}

/// 渲染资源行左侧 40x40 图标容器（优先归档内嵌图，否则回退类别图标）。
pub(super) fn render_resource_icon(
    icon: Option<CachedIcon>,
    kind: ResourceKind,
    enabled: bool,
    tokens: ThemeTokens,
) -> impl IntoElement {
    let icon_box = div()
        .size(px(40.0))
        .flex_shrink_0()
        .rounded(LayoutTokens::radius_sm())
        .bg(tokens.surface_item)
        .border_1()
        .border_color(tokens.border_subtle)
        .overflow_hidden()
        .flex()
        .items_center()
        .justify_center();

    if let Some(cached) = icon {
        let mut inner = div()
            .size_full()
            .overflow_hidden()
            .rounded(LayoutTokens::radius_sm());
        if cached.light_backdrop {
            inner = inner.bg(gpui_kit::rgb(0xFFFFFF));
        }
        icon_box.child(
            inner.child(
                img(cached.image)
                    .size_full()
                    .rounded(LayoutTokens::radius_sm())
                    .object_fit(ObjectFit::Cover),
            ),
        )
    } else {
        icon_box.child(
            Icon::new(kind_icon(kind))
                .size(px(18.0))
                .text_color(if enabled {
                    tokens.accent
                } else {
                    tokens.text_muted
                }),
        )
    }
}

/// 渲染单条实例资源表格行（严格对齐设计原型三列布局：项目 | 版本 | 操作）。
#[allow(clippy::too_many_arguments)]
pub(super) fn render_content_row(
    idx: usize,
    is_last: bool,
    view: InstanceResourceView,
    icon: Option<CachedIcon>,
    update_candidate: Option<ResourceUpdateCandidate>,
    is_updating_this: bool,
    any_updating: bool,
    instance_id: String,
    mc_version: String,
    loader_kind: LoaderKind,
    mod_list_style: silex_core::config::ModListStyle,
    tokens: ThemeTokens,
) -> impl IntoElement {
    let kind = view.reference.kind;
    let enabled = view.reference.enabled;
    let display_name = resource_display_name(&view);
    let author_or_kind = view
        .blob
        .as_ref()
        .and_then(|b| format_authors_summary(&b.metadata.authors))
        .unwrap_or_else(|| kind_label(kind));

    let file_name = resource_file_name(&view.reference.relative_path);
    let version_text = view
        .blob
        .as_ref()
        .and_then(|b| b.metadata.version.clone())
        .filter(|v| !v.trim().is_empty())
        .unwrap_or_else(|| file_name.clone());
    let (primary_title, project_subtitle, version_subtitle) = match mod_list_style {
        silex_core::config::ModListStyle::TitleAndFile => {
            (display_name, Some(author_or_kind), Some(file_name))
        }
        silex_core::config::ModListStyle::FileAndTitle => {
            let sub = if display_name != file_name {
                display_name
            } else {
                author_or_kind.clone()
            };
            (file_name, Some(sub), Some(author_or_kind))
        }
        silex_core::config::ModListStyle::FileOnly => (file_name, None, None),
    };
    let view_for_jump = view.clone();
    let view_for_switch = view.clone();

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
                            switch_actions::open_resource_in_downloads(cx, view_for_jump.clone());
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
        idx,
        version_text,
        version_subtitle,
        enabled,
        update_candidate,
        is_updating_this,
        any_updating,
        instance_id.clone(),
        mc_version,
        loader_kind,
        view_for_switch,
        tokens,
    );

    let actions_col = render_content_actions(
        idx,
        view.reference.relative_path,
        enabled,
        instance_id,
        tokens,
    );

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

#[allow(clippy::too_many_arguments)]
fn render_version_column(
    idx: usize,
    version_text: String,
    version_subtitle: Option<String>,
    enabled: bool,
    update_candidate: Option<ResourceUpdateCandidate>,
    is_updating_this: bool,
    any_updating: bool,
    instance_id: String,
    mc_version: String,
    loader_kind: LoaderKind,
    view_for_switch: InstanceResourceView,
    tokens: ThemeTokens,
) -> impl IntoElement {
    let status_icon = if let Some(cand) = update_candidate {
        let can_click = !any_updating && !is_updating_this;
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
                        res_maintenance::apply_single_update(cx, instance_id.clone(), cand.clone());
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
                switch_actions::open_version_switch_modal(
                    cx,
                    instance_id.clone(),
                    mc_version.clone(),
                    loader_kind,
                    view_for_switch.clone(),
                );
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
    relative_path: String,
    enabled: bool,
    instance_id: String,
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
                        toggle_inst.clone(),
                        toggle_rel.clone(),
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
                    res_actions::remove_resource(cx, remove_inst.clone(), remove_rel.clone());
                })
                .child(Icon::new(IconName::Trash).size(px(14.0))),
        )
}

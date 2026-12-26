//! 单个实例资源行渲染（内嵌图标/回退图标、元数据徽标、链接方式、单项更新与启停/移除）。

use std::sync::Arc;

use gpui_kit::assets::IconName;
use gpui_kit::component::Disableable as _;
use gpui_kit::component::Icon;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::switch::Switch;
use gpui_kit::{
    FontWeight, Image, InteractiveElement, IntoElement, ObjectFit, ParentElement,
    StatefulInteractiveElement, Styled, StyledImage as _, div, img, px,
};
use rust_i18n::t;
use silex_content::modrinth::ResourceUpdateCandidate;
use silex_content::store::{InstanceResourceView, LinkMode, ResourceKind};

use crate::components::{StatusBadge, Tone};
use crate::state::downloads::community::format_file_size;
use crate::state::instances::resources::actions as res_actions;
use crate::state::instances::resources::helpers::{
    format_authors_summary, resource_display_name, resource_file_name,
};
use crate::state::instances::resources::maintenance as res_maintenance;
use crate::theme::{LayoutTokens, ThemeTokens};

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
    icon: Option<Arc<Image>>,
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

    if let Some(image) = icon {
        icon_box.child(
            img(image)
                .size(px(36.0))
                .rounded(px(6.0))
                .object_fit(ObjectFit::Cover),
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

/// 渲染单条实例资源记录行。
#[allow(clippy::too_many_arguments)]
pub(super) fn render_content_row(
    idx: usize,
    view: InstanceResourceView,
    icon: Option<Arc<Image>>,
    update_candidate: Option<ResourceUpdateCandidate>,
    is_updating_this: bool,
    any_updating: bool,
    instance_id: String,
    tokens: ThemeTokens,
) -> impl IntoElement {
    let kind = view.reference.kind;
    let enabled = view.reference.enabled;
    let meta = render_content_meta(&view, tokens);
    let update = update_candidate.map(|cand| (cand, is_updating_this, any_updating));
    let actions = render_content_actions(
        idx,
        view.reference.relative_path,
        enabled,
        update,
        instance_id,
        tokens,
    );

    div()
        .id(("inst-content-row", idx))
        .w_full()
        .px(px(14.0))
        .py(px(10.0))
        .border_b_1()
        .border_color(tokens.border_subtle)
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .gap(px(12.0))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(12.0))
                .child(render_resource_icon(icon, kind, enabled, tokens))
                .child(meta),
        )
        .child(actions)
}

/// 渲染资源行标题徽标与副标题元信息。
fn render_content_meta(
    view: &InstanceResourceView,
    tokens: ThemeTokens,
) -> impl IntoElement + use<> {
    let display_name = resource_display_name(view);
    let file_name = resource_file_name(&view.reference.relative_path);
    let reference = &view.reference;
    let blob = &view.blob;

    let version = blob
        .as_ref()
        .and_then(|b| b.metadata.version.clone())
        .filter(|v| !v.trim().is_empty());
    let authors = blob
        .as_ref()
        .and_then(|b| format_authors_summary(&b.metadata.authors));
    let is_modrinth = blob
        .as_ref()
        .is_some_and(|b| b.modrinth_project_id.is_some());
    let size_text = blob.as_ref().map(|b| format_file_size(b.hashes.size));
    let link_badge = match reference.link_mode {
        LinkMode::HardLink => (t!("versions.content_link_hard").to_string(), Tone::Success),
        LinkMode::CopiedFallback => (t!("versions.content_link_copy").to_string(), Tone::Neutral),
    };

    let mut meta_parts = Vec::new();
    if let Some(a) = authors {
        meta_parts.push(t!("versions.content_authors", authors = a).to_string());
    }
    meta_parts.push(file_name);
    if let Some(s) = size_text {
        meta_parts.push(s);
    }
    let subtitle = meta_parts.join(" · ");

    let mut title_row = div()
        .flex()
        .flex_row()
        .flex_wrap()
        .items_center()
        .gap(px(6.0))
        .child(
            div()
                .text_size(px(13.5))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(if reference.enabled {
                    tokens.text_strong
                } else {
                    tokens.text_muted
                })
                .child(display_name),
        );

    if let Some(ver) = version {
        title_row = title_row.child(StatusBadge::new(ver).tone(Tone::Neutral));
    }
    title_row = title_row
        .child(
            StatusBadge::new(kind_label(reference.kind)).tone(if reference.enabled {
                Tone::Accent
            } else {
                Tone::Neutral
            }),
        )
        .child(StatusBadge::new(link_badge.0).tone(link_badge.1));
    if is_modrinth {
        title_row = title_row.child(
            StatusBadge::new(t!("versions.content_source_modrinth").to_string()).tone(Tone::Info),
        );
    }

    div()
        .flex_1()
        .min_w_0()
        .flex()
        .flex_col()
        .gap(px(3.0))
        .child(title_row)
        .child(
            div()
                .text_size(px(11.5))
                .text_color(tokens.text_muted)
                .overflow_hidden()
                .child(subtitle),
        )
}

/// 渲染资源行右侧操作区（单项更新、启用开关与删除按钮）。
fn render_content_actions(
    idx: usize,
    relative_path: String,
    enabled: bool,
    update: Option<(ResourceUpdateCandidate, bool, bool)>,
    instance_id: String,
    tokens: ThemeTokens,
) -> impl IntoElement {
    let toggle_rel = relative_path.clone();
    let toggle_inst = instance_id.clone();
    let target_enabled = !enabled;
    let remove_rel = relative_path;
    let remove_inst = instance_id.clone();

    let mut actions = div()
        .flex()
        .flex_row()
        .flex_shrink_0()
        .items_center()
        .gap(px(8.0));
    if let Some((cand, is_updating_this, any_updating)) = update {
        let latest_ver = cand.latest_version.version_number.clone();
        let upd_inst = instance_id;
        actions = actions
            .child(
                StatusBadge::new(
                    t!("versions.content_update_available", version = latest_ver).to_string(),
                )
                .tone(Tone::Warning),
            )
            .child(
                Button::new(("inst-content-upd", idx))
                    .primary()
                    .label(if is_updating_this {
                        t!("versions.content_updating").to_string()
                    } else {
                        t!("versions.content_update_one").to_string()
                    })
                    .disabled(any_updating)
                    .on_click(move |_, _, cx| {
                        res_maintenance::apply_single_update(cx, upd_inst.clone(), cand.clone());
                    }),
            );
    }

    actions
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
                .size(px(30.0))
                .rounded(LayoutTokens::radius_sm())
                .bg(tokens.status_danger_bg)
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .on_click(move |_, _, cx| {
                    res_actions::remove_resource(cx, remove_inst.clone(), remove_rel.clone());
                })
                .child(
                    Icon::new(IconName::Delete)
                        .size(px(14.0))
                        .text_color(tokens.status_danger),
                ),
        )
}

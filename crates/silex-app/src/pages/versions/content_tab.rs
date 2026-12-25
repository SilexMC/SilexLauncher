//! 实例详情页「内容」标签视图（对接 `ResourcesStoreState` 与全局 CAS 自动纳管）。

use gpui_kit::assets::IconName;
use gpui_kit::component::Icon;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::switch::Switch;
use gpui_kit::{
    Context, FontWeight, InteractiveElement, IntoElement, ParentElement,
    StatefulInteractiveElement, Styled, div, px,
};
use rust_i18n::t;
use silex_content::store::{InstanceResourceView, ResourceKind};
use silex_core::instance::InstanceRecord;

use crate::components::{EmptyState, StatusBadge, Tone};
use crate::pages::versions::VersionsPage;
use crate::state::resources::actions as res_actions;
use crate::state::{AppState, DownloadCategory, NavRoute, ResourceFilterKind};
use crate::theme::{LayoutTokens, SilexTheme, ThemeTokens};

/// 渲染「内容」标签（模组 / 资源包 / 光影包筛选、启用开关与移除）。
pub(crate) fn render_content_tab(
    inst: &InstanceRecord,
    cx: &mut Context<VersionsPage>,
) -> impl IntoElement {
    let tokens = SilexTheme::tokens(cx);
    let (filter, items) = {
        let res = cx.global::<AppState>().resources.read(cx);
        (
            res.filter,
            res.filtered_items()
                .into_iter()
                .cloned()
                .collect::<Vec<_>>(),
        )
    };
    let inst_id = inst.manifest.id.clone();

    div()
        .flex()
        .flex_col()
        .gap(px(12.0))
        .child(render_content_toolbar(filter, inst_id.clone(), tokens))
        .child(if items.is_empty() {
            div()
                .w_full()
                .py(px(36.0))
                .rounded(LayoutTokens::radius_card())
                .bg(tokens.surface_card)
                .border_1()
                .border_color(tokens.border_card)
                .child(EmptyState::new(
                    IconName::Box,
                    t!("versions.content_empty").to_string(),
                ))
                .into_any_element()
        } else {
            div()
                .w_full()
                .rounded(LayoutTokens::radius_card())
                .bg(tokens.surface_card)
                .border_1()
                .border_color(tokens.border_card)
                .flex()
                .flex_col()
                .children(
                    items
                        .into_iter()
                        .enumerate()
                        .map(|(idx, view)| render_content_row(idx, view, inst_id.clone(), tokens)),
                )
                .into_any_element()
        })
}

fn render_content_toolbar(
    filter: ResourceFilterKind,
    instance_id: String,
    tokens: ThemeTokens,
) -> impl IntoElement {
    let filters = [
        (ResourceFilterKind::All, t!("versions.filter_all")),
        (ResourceFilterKind::Mod, t!("versions.filter_mods")),
        (
            ResourceFilterKind::ResourcePack,
            t!("versions.filter_resourcepacks"),
        ),
        (
            ResourceFilterKind::ShaderPack,
            t!("versions.filter_shaders"),
        ),
    ];

    div()
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .gap(px(10.0))
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(6.0))
                .children(filters.into_iter().enumerate().map(|(idx, (kind, label))| {
                    let active = filter == kind;
                    div()
                        .id(("inst-content-filter", idx))
                        .h(px(30.0))
                        .px(px(12.0))
                        .rounded(LayoutTokens::radius_pill())
                        .bg(if active {
                            tokens.accent_soft
                        } else {
                            tokens.surface_item
                        })
                        .border_1()
                        .border_color(if active {
                            tokens.accent
                        } else {
                            tokens.border_subtle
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
                            tokens.accent
                        } else {
                            tokens.text_secondary
                        })
                        .cursor_pointer()
                        .on_click(move |_, _, cx| {
                            let r = cx.global::<AppState>().resources.clone();
                            r.update(cx, |s, cx| s.set_filter(kind, cx));
                        })
                        .child(label.to_string())
                })),
        )
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(8.0))
                .child(
                    Button::new("inst-content-refresh")
                        .icon(IconName::RefreshCw)
                        .label(t!("common.refresh").to_string())
                        .on_click(move |_, _, cx| {
                            res_actions::sync_and_load_instance(cx, instance_id.clone());
                        }),
                )
                .child(
                    Button::new("inst-content-browse")
                        .primary()
                        .icon(IconName::Download)
                        .label(t!("versions.browse_content").to_string())
                        .on_click(|_, _, cx| {
                            let dl = cx.global::<AppState>().downloads.clone();
                            dl.update(cx, |s, cx| {
                                s.set_category(DownloadCategory::Mods, cx);
                            });
                            AppState::set_route(cx, NavRoute::Downloads);
                        }),
                ),
        )
}

fn render_content_row(
    idx: usize,
    view: InstanceResourceView,
    instance_id: String,
    tokens: ThemeTokens,
) -> impl IntoElement {
    let reference = view.reference;
    let kind_label = match reference.kind {
        ResourceKind::Mod => t!("versions.filter_mods").to_string(),
        ResourceKind::ResourcePack => t!("versions.filter_resourcepacks").to_string(),
        ResourceKind::ShaderPack => t!("versions.filter_shaders").to_string(),
        _ => t!("versions.filter_all").to_string(),
    };
    let file_name = reference
        .relative_path
        .rsplit('/')
        .next()
        .unwrap_or(&reference.relative_path)
        .to_owned();
    let display_name = view
        .blob
        .as_ref()
        .map(|b| b.metadata.name.clone())
        .filter(|n| !n.trim().is_empty())
        .unwrap_or_else(|| file_name.trim_end_matches(".disabled").to_owned());

    let toggle_rel = reference.relative_path.clone();
    let toggle_inst = instance_id.clone();
    let target_enabled = !reference.enabled;
    let remove_rel = reference.relative_path;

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
                .gap(px(10.0))
                .child(StatusBadge::new(kind_label).tone(if reference.enabled {
                    Tone::Accent
                } else {
                    Tone::Neutral
                }))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .min_w_0()
                        .child(
                            div()
                                .text_size(px(13.0))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(if reference.enabled {
                                    tokens.text_strong
                                } else {
                                    tokens.text_muted
                                })
                                .child(display_name),
                        )
                        .child(
                            div()
                                .text_size(px(11.0))
                                .text_color(tokens.text_muted)
                                .child(file_name),
                        ),
                ),
        )
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(8.0))
                .child(
                    Switch::new(("inst-content-toggle", idx))
                        .checked(reference.enabled)
                        .accessibility_label(if reference.enabled {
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
                            res_actions::remove_resource(
                                cx,
                                instance_id.clone(),
                                remove_rel.clone(),
                            );
                        })
                        .child(
                            Icon::new(IconName::Delete)
                                .size(px(14.0))
                                .text_color(tokens.status_danger),
                        ),
                ),
        )
}

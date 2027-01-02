//! 实例详情页壳层（无外框概览头、紧凑胶囊四标签栏与当前标签主体）。

use gpui_kit::assets::IconName;
use gpui_kit::component::Icon;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Context, ExternalPaths, FontWeight, InteractiveElement, IntoElement, ParentElement,
    StatefulInteractiveElement, Styled, div, px,
};
use rust_i18n::t;
use silex_core::instance::InstanceRecord;

use crate::app::AppState;
use crate::features::instances::core::worlds as world_actions;
use crate::features::instances::core::{
    InstanceDetailTab, InstanceStoreState, format_play_time_localized, loader_badge_label,
};
use crate::features::instances::panels::{export_tab, worlds_tab};
use crate::features::instances::resources::actions as res_actions;
use crate::features::instances::{
    InstanceStoreGlobal, InstancesPage, ResourcesStoreGlobal, render_instance_avatar,
    resources_view as content, settings_tab as settings,
};
use crate::ui::theme::{LayoutTokens, SilexTheme};
use crate::ui::top_nav::{SubTabBar, SubTabItem};
use crate::ui::widgets::DropOverlay;

/// 渲染单个实例的详情页（无外框顶部概览 + 紧凑胶囊四标签切换 + 当前标签主体）。
pub(crate) fn render_instance_detail(
    page: &InstancesPage,
    inst: &InstanceRecord,
    cx: &mut Context<InstancesPage>,
) -> impl IntoElement {
    let tab = InstanceStoreGlobal::entity(cx).read(cx).detail_tab;

    let tabs = SubTabBar::new(vec![
        SubTabItem::new("inst-tab-content", t!("versions.tab_content").to_string())
            .icon(IconName::Boxes)
            .active(tab == InstanceDetailTab::Content)
            .on_click(|_, _, cx| {
                let v = InstanceStoreGlobal::entity(cx);
                let inst_id = v.update(cx, |s, cx| {
                    s.set_detail_tab(InstanceDetailTab::Content, cx);
                    s.editing_instance().map(|i| i.manifest.id.clone())
                });
                if let Some(inst_id) = inst_id {
                    res_actions::sync_and_load_instance(cx, inst_id);
                }
            }),
        SubTabItem::new("inst-tab-worlds", t!("versions.tab_worlds").to_string())
            .icon(IconName::Globe)
            .active(tab == InstanceDetailTab::Worlds)
            .on_click(|_, _, cx| {
                let v = InstanceStoreGlobal::entity(cx);
                let inst_id = v.update(cx, |s, cx| {
                    s.set_detail_tab(InstanceDetailTab::Worlds, cx);
                    s.editing_instance().map(|i| i.manifest.id.clone())
                });
                if let Some(inst_id) = inst_id {
                    world_actions::refresh_instance_worlds(cx, inst_id);
                }
            }),
        SubTabItem::new("inst-tab-settings", t!("versions.tab_settings").to_string())
            .icon(IconName::Settings)
            .active(tab == InstanceDetailTab::Settings)
            .on_click(|_, _, cx| {
                let v = InstanceStoreGlobal::entity(cx);
                v.update(cx, |s, cx| {
                    s.set_detail_tab(InstanceDetailTab::Settings, cx);
                });
            }),
        SubTabItem::new("inst-tab-export", t!("versions.tab_export").to_string())
            .icon(IconName::Upload)
            .active(tab == InstanceDetailTab::Export)
            .on_click(|_, _, cx| {
                let v = InstanceStoreGlobal::entity(cx);
                v.update(cx, |s, cx| s.set_detail_tab(InstanceDetailTab::Export, cx));
            }),
    ])
    .pill_track();

    let body = match tab {
        InstanceDetailTab::Content => {
            content::render_content_tab(page, inst, cx).into_any_element()
        }
        InstanceDetailTab::Worlds => {
            worlds_tab::render_worlds_tab(page, inst, cx).into_any_element()
        }
        InstanceDetailTab::Settings => {
            settings::render_settings_tab(page, inst, cx).into_any_element()
        }
        InstanceDetailTab::Export => {
            export_tab::render_export_tab(page, inst, cx).into_any_element()
        }
    };

    let is_settings = tab == InstanceDetailTab::Settings;
    let is_no_scroll = matches!(tab, InstanceDetailTab::Settings | InstanceDetailTab::Export);
    let tokens = SilexTheme::tokens(cx);
    let has_active_drag = cx.has_active_drag();

    let scroll_shell = div()
        .id("versions-detail-page")
        .flex_1()
        .min_h_0()
        .w_full()
        .when(is_no_scroll, Styled::overflow_hidden)
        .when(!is_no_scroll, StatefulInteractiveElement::overflow_y_scroll)
        .px(px(LayoutTokens::PAGE_PADDING))
        .pt(px(18.0))
        .pb(px(16.0))
        .flex()
        .flex_col()
        .gap(px(12.0))
        .child(render_detail_hero(inst, cx))
        .child(tabs)
        .child(body);

    let root = div()
        .relative()
        .flex_1()
        .min_h_0()
        .w_full()
        .flex()
        .flex_col();

    match tab {
        InstanceDetailTab::Content => root
            .id("inst-content-drop-zone")
            .group("inst-content-drop-zone")
            .on_drag_move::<ExternalPaths>(|_, window, _| {
                window.refresh();
            })
            .on_drop(|external: &ExternalPaths, _, cx| {
                let target = InstanceStoreGlobal::entity(cx)
                    .read(cx)
                    .editing_instance()
                    .map(|i| i.manifest.id.clone());
                let active_filter = ResourcesStoreGlobal::entity(cx).read(cx).active.filter;
                if let Some(inst_id) = target {
                    res_actions::import_local_files(
                        cx,
                        inst_id,
                        external.paths().to_vec(),
                        active_filter,
                    );
                }
            })
            .child(scroll_shell)
            .child(content::version_switch_modal::render_version_switch_modal(
                cx,
            ))
            .when(has_active_drag, |el| {
                el.child(DropOverlay::new(
                    "inst-content-drop-zone",
                    IconName::Boxes,
                    t!("versions.drop_content_title").to_string(),
                    t!("versions.drop_content_desc").to_string(),
                    tokens,
                ))
            })
            .into_any_element(),
        InstanceDetailTab::Worlds => root
            .id("inst-worlds-drop-zone")
            .group("inst-worlds-drop-zone")
            .on_drag_move::<ExternalPaths>(|_, window, _| {
                window.refresh();
            })
            .on_drop(|external: &ExternalPaths, _, cx| {
                let target = InstanceStoreGlobal::entity(cx)
                    .read(cx)
                    .editing_instance()
                    .map(|i| i.manifest.id.clone());
                if let Some(inst_id) = target {
                    world_actions::import_worlds(cx, inst_id, external.paths().to_vec());
                }
            })
            .child(scroll_shell)
            .child(content::version_switch_modal::render_version_switch_modal(
                cx,
            ))
            .when(has_active_drag, |el| {
                el.child(DropOverlay::new(
                    "inst-worlds-drop-zone",
                    IconName::Globe,
                    t!("versions.drop_worlds_title").to_string(),
                    t!("versions.drop_worlds_desc").to_string(),
                    tokens,
                ))
            })
            .into_any_element(),
        InstanceDetailTab::Settings | InstanceDetailTab::Export => root
            .child(scroll_shell)
            .child(content::version_switch_modal::render_version_switch_modal(
                cx,
            ))
            .when(is_settings, |el| {
                el.child(settings::render_settings_dirty_bar(page, inst, cx))
            })
            .into_any_element(),
    }
}

fn render_detail_hero(inst: &InstanceRecord, cx: &mut Context<InstancesPage>) -> impl IntoElement {
    let tokens = SilexTheme::tokens(cx);

    div()
        .w_full()
        .flex_shrink_0()
        .pb(px(12.0))
        .border_b_1()
        .border_color(tokens.border_subtle)
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .gap(px(14.0))
        .child(render_detail_hero_identity(inst, tokens))
        .child(
            div()
                .id("inst-detail-open-dir")
                .size(px(36.0))
                .rounded(LayoutTokens::radius_sm())
                .bg(tokens.surface_item)
                .border_1()
                .border_color(tokens.border_subtle)
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .hover(move |s| s.bg(tokens.surface_item_hover))
                .on_click(|_, _, cx| {
                    let store = InstanceStoreGlobal::entity(cx).read(cx);
                    if let Some(inst) = store.editing_instance() {
                        AppState::open_folder(&inst.instance_dir);
                    }
                })
                .child(
                    Icon::new(IconName::FolderOpen)
                        .size(px(15.0))
                        .text_color(tokens.text_secondary),
                ),
        )
}

fn render_detail_hero_identity(
    inst: &InstanceRecord,
    tokens: crate::ui::theme::ThemeTokens,
) -> impl IntoElement {
    let mut meta_parts = vec![format!("MC {}", inst.manifest.mc_version)];
    if let Some(loader) = loader_badge_label(&inst.manifest.loader) {
        meta_parts.push(loader);
    }
    if let Some(play) = format_play_time_localized(inst.manifest.play_time_secs) {
        meta_parts.push(play);
    }
    let meta_text = meta_parts.join(" · ");

    div()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(14.0))
        .child(
            div()
                .id("inst-detail-back")
                .size(px(34.0))
                .rounded(LayoutTokens::radius_sm())
                .bg(tokens.surface_item)
                .border_1()
                .border_color(tokens.border_subtle)
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .hover(move |s| s.bg(tokens.surface_item_hover))
                .on_click(|_, _, cx| {
                    let v = InstanceStoreGlobal::entity(cx);
                    v.update(cx, InstanceStoreState::close_detail);
                })
                .child(
                    Icon::new(IconName::ArrowLeft)
                        .size(px(15.0))
                        .text_color(tokens.text_primary),
                ),
        )
        .child(
            div()
                .size(px(44.0))
                .rounded(px(10.0))
                .bg(tokens.surface_item)
                .border_1()
                .border_color(tokens.border_subtle)
                .overflow_hidden()
                .flex()
                .items_center()
                .justify_center()
                .child(render_instance_avatar(inst, 40.0, 8.0)),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(3.0))
                .child(
                    div()
                        .text_size(px(20.0))
                        .font_weight(FontWeight::BOLD)
                        .text_color(tokens.text_strong)
                        .child(inst.manifest.name.clone()),
                )
                .child(
                    div()
                        .text_size(px(12.5))
                        .text_color(tokens.text_muted)
                        .child(meta_text),
                ),
        )
}

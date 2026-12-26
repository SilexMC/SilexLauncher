//! 内容标签工具栏（搜索、导入、全局库复用、更新检查、GC、分类筛选与统计摘要）。

use gpui_kit::assets::IconName;
use gpui_kit::component::Disableable as _;
use gpui_kit::component::Icon;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::Input;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    FontWeight, InteractiveElement, IntoElement, ParentElement, PathPromptOptions,
    StatefulInteractiveElement, Styled, div, px,
};
use rust_i18n::t;
use silex_content::store::BlobSearchQuery;

use crate::pages::versions::VersionsPage;
use crate::state::resources::actions as res_actions;
use crate::state::resources::maintenance as res_maintenance;
use crate::state::{AppState, DownloadCategory, NavRoute, ResourceFilterKind};
use crate::theme::{LayoutTokens, ThemeTokens};

/// 工具栏渲染快照。
pub(super) struct ToolbarSnapshot {
    pub(super) filter: ResourceFilterKind,
    pub(super) total_count: usize,
    pub(super) enabled_count: usize,
    pub(super) linked_count: usize,
    pub(super) filter_counts: [usize; 4],
    pub(super) syncing: bool,
    pub(super) checking_updates: bool,
    pub(super) updating: bool,
    pub(super) gc_running: bool,
    pub(super) library_drawer_open: bool,
    pub(super) instance_id: String,
}

/// 渲染两行工具栏（第一行搜索与操作按钮，第二行分类筛选 pill 与统计摘要）。
pub(super) fn render_content_toolbar(
    page: &VersionsPage,
    snap: ToolbarSnapshot,
    tokens: ThemeTokens,
) -> impl IntoElement {
    div()
        .flex()
        .flex_col()
        .gap(px(10.0))
        .child(render_action_row(page, &snap, tokens))
        .child(render_filter_row(&snap, tokens))
}

fn render_action_row(
    page: &VersionsPage,
    snap: &ToolbarSnapshot,
    tokens: ThemeTokens,
) -> impl IntoElement {
    let import_id = snap.instance_id.clone();
    let import_filter = snap.filter;
    let check_id = snap.instance_id.clone();
    let refresh_id = snap.instance_id.clone();

    div()
        .flex()
        .flex_row()
        .flex_wrap()
        .items_center()
        .justify_between()
        .gap(px(8.0))
        .child(
            div()
                .w(px(260.0))
                .h(px(34.0))
                .px(px(11.0))
                .rounded(LayoutTokens::radius_sm())
                .bg(tokens.surface_input)
                .border_1()
                .border_color(tokens.border_card)
                .flex()
                .flex_row()
                .items_center()
                .gap(px(8.0))
                .child(
                    Icon::new(IconName::Search)
                        .size(px(14.0))
                        .text_color(tokens.text_muted),
                )
                .child(
                    div().flex_1().min_w_0().child(
                        Input::new(&page.content_search_input)
                            .appearance(false)
                            .bordered(false)
                            .focus_bordered(false),
                    ),
                ),
        )
        .child(
            div()
                .flex()
                .flex_row()
                .flex_wrap()
                .items_center()
                .gap(px(6.0))
                .child(
                    Button::new("inst-content-import")
                        .icon(IconName::Plus)
                        .label(t!("versions.content_import_local").to_string())
                        .on_click(move |_, _, cx| {
                            let receiver = cx.prompt_for_paths(PathPromptOptions {
                                files: true,
                                directories: false,
                                multiple: true,
                                prompt: None,
                            });
                            let inst_id = import_id.clone();
                            cx.spawn(async move |cx| {
                                if let Ok(Ok(Some(paths))) = receiver.await
                                    && !paths.is_empty()
                                {
                                    cx.update(|cx| {
                                        res_actions::import_local_files(
                                            cx,
                                            inst_id,
                                            paths,
                                            import_filter,
                                        );
                                    });
                                }
                            })
                            .detach();
                        }),
                )
                .child(
                    Button::new("inst-content-library")
                        .icon(IconName::Database)
                        .label(t!("versions.content_global_library").to_string())
                        .when(snap.library_drawer_open, |b| b.primary())
                        .on_click(|_, _, cx| {
                            let resources = cx.global::<AppState>().resources.clone();
                            let mut opened = false;
                            resources.update(cx, |s, cx| {
                                s.toggle_library_drawer(cx);
                                opened = s.library_drawer_open;
                            });
                            if opened {
                                res_actions::search_global_blobs(cx, BlobSearchQuery::default());
                            }
                        }),
                )
                .child(
                    Button::new("inst-content-check-updates")
                        .icon(IconName::RefreshCw)
                        .label(if snap.checking_updates {
                            t!("versions.content_checking_updates").to_string()
                        } else {
                            t!("versions.content_check_updates").to_string()
                        })
                        .disabled(snap.checking_updates || snap.updating)
                        .on_click(move |_, _, cx| {
                            res_maintenance::check_instance_updates(cx, check_id.clone());
                        }),
                )
                .child(
                    Button::new("inst-content-gc")
                        .icon(IconName::Trash)
                        .label(if snap.gc_running {
                            t!("versions.content_cleaning_orphans").to_string()
                        } else {
                            t!("versions.content_clean_orphans").to_string()
                        })
                        .disabled(snap.gc_running)
                        .on_click(|_, _, cx| {
                            res_maintenance::run_garbage_collection(cx);
                        }),
                )
                .child(
                    Button::new("inst-content-refresh")
                        .icon(IconName::RefreshCw)
                        .label(t!("common.refresh").to_string())
                        .disabled(snap.syncing)
                        .on_click(move |_, _, cx| {
                            res_actions::sync_and_load_instance(cx, refresh_id.clone());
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

fn render_filter_row(snap: &ToolbarSnapshot, tokens: ThemeTokens) -> impl IntoElement {
    let filters = [
        (
            ResourceFilterKind::All,
            t!("versions.filter_all"),
            snap.filter_counts[0],
        ),
        (
            ResourceFilterKind::Mod,
            t!("versions.filter_mods"),
            snap.filter_counts[1],
        ),
        (
            ResourceFilterKind::ResourcePack,
            t!("versions.filter_resourcepacks"),
            snap.filter_counts[2],
        ),
        (
            ResourceFilterKind::ShaderPack,
            t!("versions.filter_shaders"),
            snap.filter_counts[3],
        ),
    ];

    let summary = t!(
        "versions.content_summary",
        total = snap.total_count,
        enabled = snap.enabled_count,
        linked = snap.linked_count
    )
    .to_string();

    div()
        .flex()
        .flex_row()
        .flex_wrap()
        .items_center()
        .justify_between()
        .gap(px(10.0))
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(6.0))
                .children(
                    filters
                        .into_iter()
                        .enumerate()
                        .map(|(idx, (kind, label, count))| {
                            let active = snap.filter == kind;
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
                                .flex_row()
                                .items_center()
                                .gap(px(5.0))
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
                                .child(
                                    div()
                                        .text_size(px(11.0))
                                        .text_color(if active {
                                            tokens.accent
                                        } else {
                                            tokens.text_muted
                                        })
                                        .child(count.to_string()),
                                )
                        }),
                ),
        )
        .child(
            div()
                .text_size(px(11.5))
                .text_color(tokens.text_muted)
                .child(summary),
        )
}

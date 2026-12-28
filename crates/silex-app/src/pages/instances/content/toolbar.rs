//! 内容标签单行工具栏（搜索、分类筛选胶囊、更多操作弹出菜单、刷新与浏览内容）。

use gpui_kit::Anchor;
use gpui_kit::assets::IconName;
use gpui_kit::component::Disableable as _;
use gpui_kit::component::Icon;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::Input;
use gpui_kit::component::popover::Popover;
use gpui_kit::{
    FontWeight, InteractiveElement, IntoElement, ParentElement, PathPromptOptions,
    StatefulInteractiveElement, Styled, div, px,
};
use rust_i18n::t;
use silex_content::store::BlobSearchQuery;

use crate::features::downloads::DownloadCategory;
use crate::pages::instances::InstancesPage;
use crate::state::downloads::community::{
    actions as community_actions, category_to_project_type, instance_loader_slug,
};
use crate::state::instances::resources::{
    ResourceFilterKind, actions as res_actions, maintenance as res_maintenance,
};
use crate::state::{AppState, NavRoute};
use crate::ui::theme::{LayoutTokens, ThemeTokens};

/// 工具栏渲染快照。
pub(super) struct ToolbarSnapshot {
    pub(super) filter: ResourceFilterKind,
    pub(super) total_count: usize,
    pub(super) syncing: bool,
    pub(super) checking_updates: bool,
    pub(super) updating: bool,
    pub(super) rolling_back: bool,
    pub(super) library_drawer_open: bool,
    pub(super) snapshots_drawer_open: bool,
    pub(super) snapshots_count: usize,
    pub(super) instance_id: String,
}

/// 渲染单行紧凑工具栏（左侧搜索 + 分类胶囊，右侧更多操作 + 刷新 + 浏览内容）。
pub(super) fn render_content_toolbar(
    page: &InstancesPage,
    snap: ToolbarSnapshot,
    tokens: ThemeTokens,
) -> impl IntoElement {
    div()
        .w_full()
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
                .flex_wrap()
                .items_center()
                .gap(px(8.0))
                .child(render_search_box(page, tokens))
                .child(render_filter_pills(&snap, tokens)),
        )
        .child(render_action_buttons(&snap, tokens))
}

fn render_search_box(page: &InstancesPage, tokens: ThemeTokens) -> impl IntoElement {
    div()
        .w(px(236.0))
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
        )
}

fn render_filter_pills(snap: &ToolbarSnapshot, tokens: ThemeTokens) -> impl IntoElement {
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
        .gap(px(6.0))
        .children(filters.into_iter().enumerate().map(|(idx, (kind, label))| {
            render_filter_pill(idx, kind, label.to_string(), snap.filter == kind, tokens)
        }))
}

fn render_filter_pill(
    idx: usize,
    kind: ResourceFilterKind,
    label: String,
    active: bool,
    tokens: ThemeTokens,
) -> impl IntoElement {
    div()
        .id(("inst-content-filter", idx))
        .h(px(32.0))
        .px(px(13.0))
        .rounded_full()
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
        .text_size(px(12.5))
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
        .hover(move |s| {
            if active {
                s
            } else {
                s.bg(tokens.surface_item_hover)
                    .text_color(tokens.text_primary)
            }
        })
        .on_click(move |_, _, cx| {
            let r = cx.global::<AppState>().resources.clone();
            r.update(cx, |s, cx| s.set_filter(kind, cx));
        })
        .child(label)
}

fn render_action_buttons(snap: &ToolbarSnapshot, tokens: ThemeTokens) -> impl IntoElement {
    let refresh_id = snap.instance_id.clone();
    let browse_id = snap.instance_id.clone();
    let browse_filter = snap.filter;

    let mut row = div()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(8.0))
        .child(render_more_actions_popover(snap, tokens));

    if snap.snapshots_count > 0 {
        row = row.child(
            Button::new("inst-content-rollback-btn")
                .icon(IconName::WindowRestore)
                .label(t!("versions.content_rollback_btn").to_string())
                .disabled(snap.rolling_back)
                .on_click(|_, _, cx| {
                    let resources = cx.global::<AppState>().resources.clone();
                    resources.update(cx, |s, cx| s.toggle_snapshots_drawer(cx));
                }),
        );
    }

    row.child(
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
            .icon(IconName::Globe)
            .label(t!("versions.browse_content").to_string())
            .on_click(move |_, _, cx| {
                let target_cat = match browse_filter {
                    ResourceFilterKind::ResourcePack => DownloadCategory::Resourcepacks,
                    ResourceFilterKind::ShaderPack => DownloadCategory::Shaders,
                    ResourceFilterKind::All | ResourceFilterKind::Mod => DownloadCategory::Mods,
                };
                let inst_info = {
                    let ver = cx.global::<AppState>().instances.read(cx);
                    ver.instances
                        .iter()
                        .find(|i| i.manifest.id == browse_id)
                        .map(|i| {
                            (
                                i.manifest.mc_version.clone(),
                                instance_loader_slug(i.manifest.loader.kind).map(str::to_owned),
                            )
                        })
                };
                let dl = crate::features::downloads::DownloadStoreGlobal::entity(cx);
                dl.update(cx, |s, cx| {
                    s.set_category(target_cat, cx);
                });
                if let Some(pt) = category_to_project_type(target_cat) {
                    if let Some((mc_ver, loader)) = inst_info {
                        let mr = cx.global::<AppState>().community.clone();
                        mr.update(cx, |s, cx| {
                            s.preset_for_instance(pt, browse_id.clone(), mc_ver, loader, cx);
                        });
                        // 先完成路由切换再发起新搜索，避免 transition_route 中的图标恢复逻辑干扰本次搜索批次
                        AppState::set_route(cx, NavRoute::Downloads);
                        community_actions::search_projects(cx, true);
                    } else {
                        AppState::set_route(cx, NavRoute::Downloads);
                        community_actions::switch_project_type_and_search(cx, pt);
                    }
                } else {
                    AppState::set_route(cx, NavRoute::Downloads);
                }
            }),
    )
}

fn render_more_actions_popover(snap: &ToolbarSnapshot, tokens: ThemeTokens) -> impl IntoElement {
    let import_id = snap.instance_id.clone();
    let import_filter = snap.filter;
    let check_id = snap.instance_id.clone();
    let checking_updates = snap.checking_updates;
    let updating = snap.updating;
    let rolling_back = snap.rolling_back;
    let drawer_open = snap.library_drawer_open;
    let snapshots_open = snap.snapshots_drawer_open;
    let snapshots_count = snap.snapshots_count;

    Popover::new("inst-content-more-popover")
        .anchor(Anchor::TopRight)
        .trigger(Button::new("inst-content-more-trigger").icon(IconName::SlidersHorizontal))
        .content(move |_, _, _| {
            let import_id = import_id.clone();
            let check_id = check_id.clone();
            div()
                .w(px(176.0))
                .p(px(4.0))
                .flex()
                .flex_col()
                .gap(px(2.0))
                .child(render_menu_item(
                    "inst-content-import",
                    IconName::Plus,
                    t!("versions.content_import_local").to_string(),
                    false,
                    false,
                    tokens,
                    move |cx| {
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
                    },
                ))
                .child(render_menu_item(
                    "inst-content-library",
                    IconName::Database,
                    t!("versions.content_global_library").to_string(),
                    drawer_open,
                    false,
                    tokens,
                    |cx| {
                        let resources = cx.global::<AppState>().resources.clone();
                        let mut opened = false;
                        resources.update(cx, |s, cx| {
                            s.toggle_library_drawer(cx);
                            opened = s.library_drawer_open;
                        });
                        if opened {
                            res_actions::search_global_blobs(cx, BlobSearchQuery::default());
                        }
                    },
                ))
                .child(render_menu_item(
                    "inst-content-check-updates",
                    IconName::RefreshCw,
                    if checking_updates {
                        t!("versions.content_checking_updates").to_string()
                    } else {
                        t!("versions.content_check_updates").to_string()
                    },
                    false,
                    checking_updates || updating || rolling_back,
                    tokens,
                    move |cx| {
                        res_maintenance::check_instance_updates(cx, check_id.clone());
                    },
                ))
                .child(render_menu_item(
                    "inst-content-snapshots",
                    IconName::WindowRestore,
                    if snapshots_count > 0 {
                        t!(
                            "versions.content_rollback_snapshots_count",
                            count = snapshots_count
                        )
                        .to_string()
                    } else {
                        t!("versions.content_rollback_snapshots").to_string()
                    },
                    snapshots_open,
                    rolling_back,
                    tokens,
                    |cx| {
                        let resources = cx.global::<AppState>().resources.clone();
                        resources.update(cx, |s, cx| s.toggle_snapshots_drawer(cx));
                    },
                ))
        })
}

fn render_menu_item(
    id: &'static str,
    icon: IconName,
    label: String,
    active: bool,
    disabled: bool,
    tokens: ThemeTokens,
    on_click: impl Fn(&mut gpui_kit::App) + 'static,
) -> impl IntoElement {
    let text_color = if disabled {
        tokens.text_muted
    } else if active {
        tokens.accent
    } else {
        tokens.text_primary
    };

    div()
        .id(id)
        .w_full()
        .h(px(32.0))
        .px(px(10.0))
        .rounded(LayoutTokens::radius_xs())
        .bg(if active {
            tokens.accent_soft
        } else {
            gpui_kit::transparent_black()
        })
        .flex()
        .flex_row()
        .items_center()
        .gap(px(8.0))
        .text_size(px(12.5))
        .text_color(text_color)
        .cursor_pointer()
        .hover(move |s| {
            if disabled {
                s
            } else {
                s.bg(tokens.surface_item_hover)
            }
        })
        .on_click(move |_, _, cx| {
            if !disabled {
                on_click(cx);
            }
        })
        .child(Icon::new(icon).size(px(14.0)).text_color(text_color))
        .child(label)
}

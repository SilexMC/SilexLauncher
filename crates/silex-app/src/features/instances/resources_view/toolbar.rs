//! 内容标签单行工具栏（操作按钮、更多操作弹出菜单、刷新与浏览内容）。

use gpui_kit::Anchor;
use gpui_kit::assets::IconName;
use gpui_kit::component::Disableable as _;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::popover::Popover;
use gpui_kit::{App, IntoElement, ParentElement, PathPromptOptions, Styled, div, px};
use rust_i18n::t;
use silex_content::modrinth::ProjectType;
use silex_content::store::BlobSearchQuery;
use silex_core::instance::LoaderKind;

use super::toolbar_filters::{
    MenuItemProps, render_filter_pills, render_menu_item, render_search_box,
};
use crate::app::AppState;
use crate::app::downloads::DownloadCategory;
use crate::app::navigation::InstanceBrowsePreset;
use crate::features::instances::resources::{
    ResourceFilterKind, ResourcesStoreState, actions as res_actions, maintenance as res_maintenance,
};
use crate::features::instances::{InstanceStoreGlobal, InstancesPage, ResourcesStoreGlobal};
use crate::ui::theme::ThemeTokens;

fn editing_instance_id(cx: &App) -> Option<String> {
    InstanceStoreGlobal::entity(cx)
        .read(cx)
        .editing_instance()
        .map(|i| i.manifest.id.clone())
}

/// 工具栏后台维护任务忙碌标志。
#[derive(Debug, Clone, Copy, Default)]
pub(super) struct ToolbarBusyFlags {
    pub(super) checking_updates: bool,
    pub(super) updating: bool,
    pub(super) rolling_back: bool,
}

/// 工具栏关联抽屉展开状态。
#[derive(Debug, Clone, Copy, Default)]
pub(super) struct ToolbarDrawerFlags {
    pub(super) library_open: bool,
    pub(super) snapshots_open: bool,
}

/// 工具栏渲染快照。
pub(super) struct ToolbarSnapshot {
    pub(super) filter: ResourceFilterKind,
    pub(super) total_count: usize,
    pub(super) syncing: bool,
    pub(super) busy: ToolbarBusyFlags,
    pub(super) drawers: ToolbarDrawerFlags,
    pub(super) snapshots_count: usize,
}

/// 渲染单行紧凑工具栏（左侧搜索 + 分类胶囊，右侧更多操作 + 刷新 + 浏览内容）。
pub(super) fn render_content_toolbar(
    page: &InstancesPage,
    snap: &ToolbarSnapshot,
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
                .child(render_filter_pills(snap, tokens)),
        )
        .child(render_action_buttons(snap, tokens))
}

fn render_action_buttons(snap: &ToolbarSnapshot, tokens: ThemeTokens) -> impl IntoElement {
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
                .disabled(snap.busy.rolling_back)
                .on_click(|_, _, cx| {
                    let resources = ResourcesStoreGlobal::entity(cx);
                    resources.update(cx, ResourcesStoreState::toggle_snapshots_drawer);
                }),
        );
    }

    row.child(
        Button::new("inst-content-refresh")
            .icon(IconName::RefreshCw)
            .label(t!("common.refresh").to_string())
            .disabled(snap.syncing)
            .on_click(|_, _, cx| {
                if let Some(instance_id) = editing_instance_id(cx) {
                    res_actions::sync_and_load_instance(cx, instance_id);
                }
            }),
    )
    .child(
        Button::new("inst-content-browse")
            .primary()
            .icon(IconName::Globe)
            .label(t!("versions.browse_content").to_string())
            .on_click(move |_, _, cx| {
                let (target_cat, project_type) = match browse_filter {
                    ResourceFilterKind::ResourcePack => {
                        (DownloadCategory::Resourcepacks, ProjectType::ResourcePack)
                    }
                    ResourceFilterKind::ShaderPack => {
                        (DownloadCategory::Shaders, ProjectType::Shader)
                    }
                    ResourceFilterKind::All | ResourceFilterKind::Mod => {
                        (DownloadCategory::Mods, ProjectType::Mod)
                    }
                };
                let preset = InstanceStoreGlobal::entity(cx)
                    .read(cx)
                    .editing_instance()
                    .map(|i| InstanceBrowsePreset {
                        instance_id: i.manifest.id.clone(),
                        mc_version: i.manifest.mc_version.clone(),
                        loader_slug: match i.manifest.loader.kind {
                            LoaderKind::Fabric => Some("fabric".to_owned()),
                            LoaderKind::NeoForge => Some("neoforge".to_owned()),
                            LoaderKind::Forge => Some("forge".to_owned()),
                            LoaderKind::Vanilla | LoaderKind::OptiFine => None,
                        },
                    });
                AppState::browse_instance_community(cx, target_cat, project_type, preset);
            }),
    )
}

fn render_more_actions_popover(snap: &ToolbarSnapshot, tokens: ThemeTokens) -> impl IntoElement {
    let import_filter = snap.filter;
    let checking_updates = snap.busy.checking_updates;
    let updating = snap.busy.updating;
    let rolling_back = snap.busy.rolling_back;
    let drawer_open = snap.drawers.library_open;
    let snapshots_open = snap.drawers.snapshots_open;
    let snapshots_count = snap.snapshots_count;

    Popover::new("inst-content-more-popover")
        .anchor(Anchor::TopRight)
        .trigger(Button::new("inst-content-more-trigger").icon(IconName::SlidersHorizontal))
        .content(move |_, _, _| {
            div()
                .w(px(176.0))
                .p(px(4.0))
                .flex()
                .flex_col()
                .gap(px(2.0))
                .child(render_menu_item(
                    MenuItemProps {
                        id: "inst-content-import",
                        icon: IconName::Plus,
                        label: t!("versions.content_import_local").to_string(),
                        active: false,
                        disabled: false,
                    },
                    tokens,
                    move |cx| {
                        let Some(inst_id) = editing_instance_id(cx) else {
                            return;
                        };
                        let receiver = cx.prompt_for_paths(PathPromptOptions {
                            files: true,
                            directories: false,
                            multiple: true,
                            prompt: None,
                        });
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
                    MenuItemProps {
                        id: "inst-content-library",
                        icon: IconName::Database,
                        label: t!("versions.content_global_library").to_string(),
                        active: drawer_open,
                        disabled: false,
                    },
                    tokens,
                    |cx| {
                        let resources = ResourcesStoreGlobal::entity(cx);
                        let mut opened = false;
                        resources.update(cx, |s, cx| {
                            s.toggle_library_drawer(cx);
                            opened = s.library.drawer_open;
                        });
                        if opened {
                            res_actions::search_global_blobs(cx, BlobSearchQuery::default());
                        }
                    },
                ))
                .child(render_menu_item(
                    MenuItemProps {
                        id: "inst-content-check-updates",
                        icon: IconName::RefreshCw,
                        label: if checking_updates {
                            t!("versions.content_checking_updates").to_string()
                        } else {
                            t!("versions.content_check_updates").to_string()
                        },
                        active: false,
                        disabled: checking_updates || updating || rolling_back,
                    },
                    tokens,
                    |cx| {
                        if let Some(inst_id) = editing_instance_id(cx) {
                            res_maintenance::check_instance_updates(cx, inst_id);
                        }
                    },
                ))
                .child(render_menu_item(
                    MenuItemProps {
                        id: "inst-content-snapshots",
                        icon: IconName::WindowRestore,
                        label: if snapshots_count > 0 {
                            t!(
                                "versions.content_rollback_snapshots_count",
                                count = snapshots_count
                            )
                            .to_string()
                        } else {
                            t!("versions.content_rollback_snapshots").to_string()
                        },
                        active: snapshots_open,
                        disabled: rolling_back,
                    },
                    tokens,
                    |cx| {
                        let resources = ResourcesStoreGlobal::entity(cx);
                        resources.update(cx, ResourcesStoreState::toggle_snapshots_drawer);
                    },
                ))
        })
}

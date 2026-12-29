//! 内容标签单行工具栏（操作按钮、更多操作弹出菜单、刷新与浏览内容）。

use gpui_kit::Anchor;
use gpui_kit::assets::IconName;
use gpui_kit::component::Disableable as _;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::popover::Popover;
use gpui_kit::{IntoElement, ParentElement, PathPromptOptions, Styled, div, px};
use rust_i18n::t;
use silex_content::modrinth::ProjectType;
use silex_content::store::BlobSearchQuery;
use silex_core::instance::LoaderKind;

use super::toolbar_filters::{render_filter_pills, render_menu_item, render_search_box};
use crate::app::AppState;
use crate::app::downloads::DownloadCategory;
use crate::app::navigation::InstanceBrowsePreset;
use crate::features::instances::InstancesPage;
use crate::features::instances::resources::{
    ResourceFilterKind, actions as res_actions, maintenance as res_maintenance,
};
use crate::ui::theme::ThemeTokens;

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
                    let resources =
                        crate::features::instances::ResourcesStoreGlobal::entity(cx).clone();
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
                let preset = {
                    let ver = crate::features::instances::InstanceStoreGlobal::entity(cx).read(cx);
                    ver.instances
                        .iter()
                        .find(|i| i.manifest.id == browse_id)
                        .map(|i| InstanceBrowsePreset {
                            instance_id: browse_id.clone(),
                            mc_version: i.manifest.mc_version.clone(),
                            loader_slug: match i.manifest.loader.kind {
                                LoaderKind::Fabric => Some("fabric".to_owned()),
                                LoaderKind::NeoForge => Some("neoforge".to_owned()),
                                LoaderKind::Forge => Some("forge".to_owned()),
                                LoaderKind::Vanilla | LoaderKind::OptiFine => None,
                            },
                        })
                };
                AppState::browse_instance_community(cx, target_cat, project_type, preset);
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
                        let resources =
                            crate::features::instances::ResourcesStoreGlobal::entity(cx).clone();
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
                        let resources =
                            crate::features::instances::ResourcesStoreGlobal::entity(cx).clone();
                        resources.update(cx, |s, cx| s.toggle_snapshots_drawer(cx));
                    },
                ))
        })
}

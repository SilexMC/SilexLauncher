//! 四大 Mod Loader 可展开版本选择卡片视图（PCL CE 风格无缝卡片 + GPUI 弹性折叠动效）。

use gpui_kit::assets::IconName;
use gpui_kit::component::Icon;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Context, FontWeight, InteractiveElement, IntoElement, ParentElement,
    StatefulInteractiveElement, Styled, Window, div, px,
};
use rust_i18n::t;
use silex_core::instance::LoaderKind;

use crate::features::downloads::DownloadsPage;
use crate::features::downloads::loader::actions as loader_actions;
use crate::features::downloads::loader::drawer::{DrawerBodyProps, render_drawer_body};
use crate::features::downloads::loader::{
    LoaderCompatNote, LoaderInstallSelection, LoaderListSlot, loader_display_name,
};
use crate::ui::theme::{LayoutTokens, ThemeTokens};
use crate::ui::widgets::motion::accordion_progress;
use crate::ui::widgets::{StatusBadge, Tone};

const DRAWER_MAX_HEIGHT_PX: f32 = 340.0;

/// Loader 槽位当前可用性状态。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LoaderSlotAvailability {
    /// 列表已加载且可用，或正在加载中。
    Available,
    /// 尚未拉取，展开时需触发拉取。
    NeedsFetch,
    /// 已加载但该 MC 版本无可用 Loader 版本。
    Unavailable,
}

/// Loader 卡片头部渲染状态快照。
struct CardHeaderState<'a> {
    selected: Option<&'a str>,
    compat_note: Option<LoaderCompatNote>,
    effective_expanded: bool,
    show_drawer: bool,
    availability: LoaderSlotAvailability,
}

/// Loader 选择卡片的渲染输入上下文。
pub(crate) struct LoaderCardProps<'a> {
    pub(crate) version_id: &'a str,
    pub(crate) kind: LoaderKind,
    pub(crate) slot: &'a LoaderListSlot,
    pub(crate) selection: &'a LoaderInstallSelection,
    pub(crate) is_expanded: bool,
}

/// 渲染单个可折叠 Mod Loader 选择卡片（头部状态栏 + 弹性开合无缝版本抽屉）。
pub(crate) fn render_loader_card(
    props: &LoaderCardProps<'_>,
    tokens: ThemeTokens,
    window: &mut Window,
    cx: &mut Context<DownloadsPage>,
) -> impl IntoElement + use<> {
    let &LoaderCardProps {
        version_id,
        kind,
        slot,
        selection,
        is_expanded,
    } = props;
    let selected = selection.selected_version(kind);
    let compat_note = selection.compat_note(kind);
    let availability = match slot {
        LoaderListSlot::Loaded(list) if list.is_empty() => LoaderSlotAvailability::Unavailable,
        LoaderListSlot::Idle => LoaderSlotAvailability::NeedsFetch,
        _ => LoaderSlotAvailability::Available,
    };
    let is_unavailable = availability == LoaderSlotAvailability::Unavailable;

    let effective_expanded = is_expanded && !is_unavailable;
    let expand_progress = accordion_progress(loader_anim_id(kind), effective_expanded, window, cx);
    let show_drawer = effective_expanded || expand_progress > 0.01;
    let card_group = loader_group_id(kind);

    let header = render_loader_card_header(
        version_id,
        kind,
        &CardHeaderState {
            selected,
            compat_note,
            effective_expanded,
            show_drawer,
            availability,
        },
        tokens,
    );

    div()
        .group(card_group)
        .w_full()
        .rounded(LayoutTokens::radius_card())
        .bg(tokens.surface_card)
        .border_1()
        .border_color(if effective_expanded || selected.is_some() {
            tokens.accent.opacity(0.45)
        } else {
            tokens.border_card
        })
        .when(!is_unavailable, |el| {
            el.hover(move |s| s.border_color(tokens.accent.opacity(0.55)))
        })
        .shadow(tokens.shadow_card())
        .overflow_hidden()
        .flex()
        .flex_col()
        .child(header)
        .when(show_drawer, |col| {
            col.child(
                div()
                    .w_full()
                    .max_h(px(DRAWER_MAX_HEIGHT_PX * expand_progress))
                    .overflow_hidden()
                    .opacity(expand_progress)
                    .pl(px(16.0))
                    .pr(px(6.0))
                    .pb(px(12.0 * expand_progress))
                    .mt(px(-6.0 * (1.0 - expand_progress)))
                    .child(render_drawer_body(
                        &DrawerBodyProps {
                            version_id,
                            kind,
                            slot,
                            selected,
                            is_expanded: effective_expanded,
                        },
                        tokens,
                        window,
                        cx,
                    )),
            )
        })
}

fn render_loader_card_header(
    version_id: &str,
    kind: LoaderKind,
    state: &CardHeaderState<'_>,
    tokens: ThemeTokens,
) -> impl IntoElement + use<> {
    let mc_for_header = version_id.to_owned();
    let card_group = loader_group_id(kind);
    let is_unavailable = state.availability == LoaderSlotAvailability::Unavailable;
    let effective_expanded = state.effective_expanded;
    let needs_fetch = state.availability == LoaderSlotAvailability::NeedsFetch;

    let mut header = div()
        .id(loader_row_id(kind))
        .w_full()
        .h(px(56.0))
        .px(px(20.0))
        .when(state.show_drawer, |el| {
            el.rounded_t(LayoutTokens::radius_card())
        })
        .when(!state.show_drawer, |el| {
            el.rounded(LayoutTokens::radius_card())
        })
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .when(!is_unavailable, |el| {
            el.cursor_pointer()
                .hover(move |s| s.bg(tokens.accent_soft.opacity(0.32)))
                .on_click(move |_, _, cx| {
                    let dl = crate::features::downloads::DownloadStoreGlobal::entity(cx);
                    let mut should_fetch = false;
                    dl.update(cx, |s, cx| {
                        if s.expanded_loader == Some(kind) {
                            s.expanded_loader = None;
                        } else {
                            s.expanded_loader = Some(kind);
                            should_fetch = needs_fetch;
                        }
                        cx.notify();
                    });
                    if should_fetch {
                        loader_actions::fetch_loader_versions(cx, mc_for_header.clone(), kind);
                    }
                })
        })
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(14.0))
                .min_w_0()
                .child(
                    div()
                        .w(px(110.0))
                        .text_size(px(14.5))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(if is_unavailable {
                            tokens.text_muted
                        } else if effective_expanded {
                            tokens.accent
                        } else {
                            tokens.text_strong
                        })
                        .when(!is_unavailable, |el| {
                            el.group_hover(card_group, move |s| s.text_color(tokens.accent))
                        })
                        .child(loader_display_name(kind)),
                )
                .child(render_status_slot(
                    kind,
                    state.selected,
                    state.compat_note,
                    effective_expanded,
                    is_unavailable,
                    tokens,
                )),
        );

    if !is_unavailable {
        header = header.child(render_loader_chevron(
            effective_expanded,
            card_group,
            tokens,
        ));
    }

    header
}

fn render_loader_chevron(
    effective_expanded: bool,
    card_group: &'static str,
    tokens: ThemeTokens,
) -> impl IntoElement + use<> {
    div()
        .text_color(if effective_expanded {
            tokens.accent
        } else {
            tokens.text_muted
        })
        .group_hover(card_group, move |s| s.text_color(tokens.accent))
        .child(
            Icon::new(if effective_expanded {
                IconName::ChevronUp
            } else {
                IconName::ChevronRight
            })
            .size(px(15.0)),
        )
}

fn render_status_slot(
    kind: LoaderKind,
    selected: Option<&str>,
    compat_note: Option<LoaderCompatNote>,
    is_expanded: bool,
    is_unavailable: bool,
    tokens: ThemeTokens,
) -> impl IntoElement + use<> {
    if let Some(ver) = selected {
        let clear_id = loader_clear_id(kind);
        return div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(8.0))
            .child(StatusBadge::new(ver.to_owned()).tone(Tone::Accent))
            .child(
                div()
                    .id(clear_id)
                    .px(px(6.0))
                    .py(px(2.0))
                    .rounded(LayoutTokens::radius_xs())
                    .text_size(px(11.5))
                    .text_color(tokens.text_muted)
                    .cursor_pointer()
                    .hover(move |s| {
                        s.bg(tokens.status_danger_bg)
                            .text_color(tokens.status_danger)
                    })
                    .on_click(move |_, _, cx| {
                        cx.stop_propagation();
                        let dl = crate::features::downloads::DownloadStoreGlobal::entity(cx);
                        dl.update(cx, |s, cx| {
                            s.loader_selection.clear_loader(kind);
                            cx.notify();
                        });
                    })
                    .child(t!("downloads.loader_clear").to_string()),
            )
            .into_any_element();
    }

    if is_unavailable {
        return div()
            .text_size(px(12.5))
            .text_color(tokens.text_muted)
            .child(t!("downloads.loader_unavailable").to_string())
            .into_any_element();
    }

    if let Some(note) = compat_note {
        let (text, color) = match note {
            LoaderCompatNote::CoexistsWithForge => (
                t!("downloads.loader_coexist_forge").to_string(),
                tokens.status_success,
            ),
            LoaderCompatNote::IncompatibleWithFabric => (
                t!("downloads.loader_conflict_fabric").to_string(),
                tokens.status_warning,
            ),
            LoaderCompatNote::IncompatibleWithNeoForge => (
                t!("downloads.loader_conflict_neoforge").to_string(),
                tokens.status_warning,
            ),
            LoaderCompatNote::IncompatibleWithOptiFine => (
                t!("downloads.loader_conflict_optifine").to_string(),
                tokens.status_warning,
            ),
        };
        return div()
            .text_size(px(12.5))
            .text_color(color)
            .child(text)
            .into_any_element();
    }

    if is_expanded {
        return div().into_any_element();
    }

    div()
        .text_size(px(12.5))
        .text_color(tokens.text_muted)
        .child(t!("downloads.loader_select_hint").to_string())
        .into_any_element()
}

const fn loader_row_id(kind: LoaderKind) -> &'static str {
    match kind {
        LoaderKind::Forge => "dl-loader-forge",
        LoaderKind::NeoForge => "dl-loader-neoforge",
        LoaderKind::Fabric => "dl-loader-fabric",
        LoaderKind::OptiFine => "dl-loader-optifine",
        LoaderKind::Vanilla => "dl-loader-vanilla",
    }
}

const fn loader_anim_id(kind: LoaderKind) -> &'static str {
    match kind {
        LoaderKind::Forge => "dl-loader-anim-forge",
        LoaderKind::NeoForge => "dl-loader-anim-neoforge",
        LoaderKind::Fabric => "dl-loader-anim-fabric",
        LoaderKind::OptiFine => "dl-loader-anim-optifine",
        LoaderKind::Vanilla => "dl-loader-anim-vanilla",
    }
}

const fn loader_group_id(kind: LoaderKind) -> &'static str {
    match kind {
        LoaderKind::Forge => "dl-loader-group-forge",
        LoaderKind::NeoForge => "dl-loader-group-neoforge",
        LoaderKind::Fabric => "dl-loader-group-fabric",
        LoaderKind::OptiFine => "dl-loader-group-optifine",
        LoaderKind::Vanilla => "dl-loader-group-vanilla",
    }
}

const fn loader_clear_id(kind: LoaderKind) -> &'static str {
    match kind {
        LoaderKind::Forge => "dl-loader-clear-forge",
        LoaderKind::NeoForge => "dl-loader-clear-neoforge",
        LoaderKind::Fabric => "dl-loader-clear-fabric",
        LoaderKind::OptiFine => "dl-loader-clear-optifine",
        LoaderKind::Vanilla => "dl-loader-clear-vanilla",
    }
}

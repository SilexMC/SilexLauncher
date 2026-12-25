//! 四大 Mod Loader 可展开版本选择卡片视图（头部状态栏、互斥/共存提示与折叠控制）。

use gpui_kit::assets::IconName;
use gpui_kit::component::Icon;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    FontWeight, InteractiveElement, IntoElement, ParentElement, StatefulInteractiveElement, Styled,
    div, px,
};
use rust_i18n::t;
use silex_core::instance::LoaderKind;

use crate::components::{StatusBadge, Tone};
use crate::pages::downloads::loader_drawer::render_drawer_body;
use crate::state::AppState;
use crate::state::downloads::loader::{
    LoaderCompatNote, LoaderInstallSelection, LoaderListSlot, loader_display_name,
};
use crate::state::downloads::loader_actions;
use crate::theme::{LayoutTokens, ThemeTokens};

/// 渲染单个可折叠 Mod Loader 选择卡片（头部状态栏 + 可选版本列表抽屉）。
pub(super) fn render_loader_card(
    version_id: &str,
    kind: LoaderKind,
    slot: &LoaderListSlot,
    selection: &LoaderInstallSelection,
    is_expanded: bool,
    tokens: ThemeTokens,
) -> impl IntoElement + use<> {
    let row_id = loader_row_id(kind);
    let name = loader_display_name(kind);
    let selected = selection.selected_version(kind).map(str::to_owned);
    let compat_note = selection.compat_note(kind);
    let needs_fetch = matches!(slot, LoaderListSlot::Idle);
    let mc_for_header = version_id.to_owned();

    let header = div()
        .id(row_id)
        .w_full()
        .h(px(52.0))
        .px(px(20.0))
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .cursor_pointer()
        .hover(move |s| s.bg(tokens.surface_item_hover))
        .on_click(move |_, _, cx| {
            let dl = cx.global::<AppState>().downloads.clone();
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
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(14.0))
                .min_w_0()
                .child(
                    div()
                        .w(px(96.0))
                        .text_size(px(14.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(tokens.text_strong)
                        .child(name),
                )
                .child(render_status_slot(
                    kind,
                    selected.clone(),
                    compat_note,
                    tokens,
                )),
        )
        .child(
            Icon::new(if is_expanded {
                IconName::ChevronDown
            } else {
                IconName::ChevronRight
            })
            .size(px(14.0))
            .text_color(tokens.text_muted),
        );

    div()
        .w_full()
        .rounded(LayoutTokens::radius_card())
        .bg(tokens.surface_card)
        .border_1()
        .border_color(if is_expanded || selected.is_some() {
            tokens.border_strong
        } else {
            tokens.border_card
        })
        .shadow(tokens.shadow_card())
        .overflow_hidden()
        .flex()
        .flex_col()
        .child(header)
        .when(is_expanded, |col| {
            col.child(
                div()
                    .w_full()
                    .border_t_1()
                    .border_color(tokens.border_subtle)
                    .bg(tokens.surface_card_elevated)
                    .px(px(16.0))
                    .py(px(12.0))
                    .child(render_drawer_body(
                        version_id,
                        kind,
                        slot,
                        selected.as_deref(),
                        tokens,
                    )),
            )
        })
}

fn render_status_slot(
    kind: LoaderKind,
    selected: Option<String>,
    compat_note: Option<LoaderCompatNote>,
    tokens: ThemeTokens,
) -> impl IntoElement + use<> {
    if let Some(ver) = selected {
        let clear_id = loader_clear_id(kind);
        return div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(8.0))
            .child(StatusBadge::new(ver).tone(Tone::Accent))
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
                        let dl = cx.global::<AppState>().downloads.clone();
                        dl.update(cx, |s, cx| {
                            s.loader_selection.clear_loader(kind);
                            cx.notify();
                        });
                    })
                    .child(t!("downloads.loader_clear").to_string()),
            )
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
            .text_size(px(12.0))
            .text_color(color)
            .child(text)
            .into_any_element();
    }

    div()
        .text_size(px(12.0))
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

const fn loader_clear_id(kind: LoaderKind) -> &'static str {
    match kind {
        LoaderKind::Forge => "dl-loader-clear-forge",
        LoaderKind::NeoForge => "dl-loader-clear-neoforge",
        LoaderKind::Fabric => "dl-loader-clear-fabric",
        LoaderKind::OptiFine => "dl-loader-clear-optifine",
        LoaderKind::Vanilla => "dl-loader-clear-vanilla",
    }
}

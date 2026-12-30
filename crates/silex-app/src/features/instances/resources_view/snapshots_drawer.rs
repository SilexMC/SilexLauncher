//! 实例资源「回滚到更新前」快照面板（展示最近快照时间/原因并支持一键回滚）。

use std::time::{SystemTime, UNIX_EPOCH};

use gpui_kit::assets::IconName;
use gpui_kit::component::Disableable as _;
use gpui_kit::component::Icon;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::{App, Context, FontWeight, IntoElement, ParentElement, Styled, div, px};
use rust_i18n::t;
use silex_content::store::{InstanceSnapshot, SnapshotReason};

use crate::features::instances::resources::maintenance as res_maintenance;
use crate::features::instances::{InstancesPage, ResourcesStoreGlobal};
use crate::ui::theme::{LayoutTokens, ThemeTokens};
use crate::ui::widgets::{EmptyState, InlineHint, StatusBadge, Tone};

fn resolve_snapshot_target(cx: &App, idx: usize) -> Option<(String, String)> {
    let res = ResourcesStoreGlobal::entity(cx).read(cx);
    res.active.active_instance_id.as_ref().and_then(|inst_id| {
        res.maintenance
            .snapshots
            .get(idx)
            .map(|s| (inst_id.clone(), s.id.clone()))
    })
}

/// 渲染可展开/收起的实例快照回滚面板。
pub(super) fn render_snapshots_drawer(
    busy: bool,
    rolling_back: bool,
    tokens: ThemeTokens,
    cx: &Context<InstancesPage>,
) -> impl IntoElement {
    let res = ResourcesStoreGlobal::entity(cx).read(cx);
    let snapshots = &res.maintenance.snapshots;

    let body = if snapshots.is_empty() {
        div()
            .py(px(16.0))
            .child(EmptyState::new(
                IconName::WindowRestore,
                t!("versions.snapshots_empty").to_string(),
            ))
            .into_any_element()
    } else {
        div()
            .flex()
            .flex_col()
            .gap(px(6.0))
            .children(
                snapshots
                    .iter()
                    .enumerate()
                    .map(|(idx, snap)| render_snapshot_row(idx, snap, busy, rolling_back, tokens)),
            )
            .into_any_element()
    };

    div()
        .w_full()
        .p(px(14.0))
        .rounded(LayoutTokens::radius_card())
        .bg(tokens.surface_card_elevated)
        .border_1()
        .border_color(tokens.border_strong)
        .flex()
        .flex_col()
        .gap(px(10.0))
        .child(render_drawer_header(tokens))
        .child(InlineHint::new(
            Tone::Info,
            t!("versions.snapshots_scope_hint").to_string(),
        ))
        .child(body)
}

fn render_drawer_header(tokens: ThemeTokens) -> impl IntoElement {
    div()
        .w_full()
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .gap(px(8.0))
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(8.0))
                .child(
                    Icon::new(IconName::WindowRestore)
                        .size(px(15.0))
                        .text_color(tokens.accent),
                )
                .child(
                    div()
                        .text_size(px(13.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(tokens.text_strong)
                        .child(t!("versions.snapshots_title").to_string()),
                ),
        )
        .child(
            Button::new("inst-snapshots-close")
                .icon(IconName::X)
                .on_click(|_, _, cx| {
                    let res = crate::features::instances::ResourcesStoreGlobal::entity(cx);
                    res.update(cx, |s, cx| s.set_snapshots_drawer(false, cx));
                }),
        )
}

fn render_snapshot_row(
    idx: usize,
    snap: &InstanceSnapshot,
    busy: bool,
    rolling_back: bool,
    tokens: ThemeTokens,
) -> impl IntoElement {
    let reason_label = snapshot_reason_label(&snap.reason);
    let time_label = format_snapshot_time(snap.created_at);
    let count_label = t!(
        "versions.snapshots_resource_count",
        count = snap.resource_count
    )
    .to_string();

    div()
        .w_full()
        .px(px(12.0))
        .py(px(9.0))
        .rounded(LayoutTokens::radius_sm())
        .bg(tokens.surface_item)
        .border_1()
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
                .gap(px(8.0))
                .child(StatusBadge::new(reason_label).tone(Tone::Info))
                .child(
                    div()
                        .text_size(px(12.5))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(tokens.text_primary)
                        .child(time_label),
                )
                .child(
                    div()
                        .text_size(px(12.0))
                        .text_color(tokens.text_muted)
                        .child(format!("· {count_label}")),
                ),
        )
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(6.0))
                .child(
                    Button::new(("inst-snapshot-rollback", idx))
                        .primary()
                        .icon(IconName::RefreshCw)
                        .label(if rolling_back {
                            t!("versions.snapshots_rolling_back").to_string()
                        } else {
                            t!("versions.snapshots_restore_btn").to_string()
                        })
                        .disabled(busy)
                        .on_click(move |_, _, cx| {
                            if let Some((inst_id, snap_id)) = resolve_snapshot_target(cx, idx) {
                                res_maintenance::rollback_instance_snapshot(cx, inst_id, snap_id);
                            }
                        }),
                )
                .child(
                    Button::new(("inst-snapshot-delete", idx))
                        .icon(IconName::Trash)
                        .disabled(busy)
                        .on_click(move |_, _, cx| {
                            if let Some((inst_id, snap_id)) = resolve_snapshot_target(cx, idx) {
                                res_maintenance::delete_instance_snapshot(cx, inst_id, snap_id);
                            }
                        }),
                ),
        )
}

fn snapshot_reason_label(reason: &SnapshotReason) -> String {
    match reason {
        SnapshotReason::BatchUpdate => t!("versions.snapshot_reason_batch_update").to_string(),
        SnapshotReason::VersionSwitch => t!("versions.snapshot_reason_version_switch").to_string(),
        SnapshotReason::Manual => t!("versions.snapshot_reason_manual").to_string(),
        SnapshotReason::Custom(raw) => raw.clone(),
    }
}

fn format_snapshot_time(created_at: i64) -> String {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    let diff = now.saturating_sub(created_at).max(0);
    if diff < 60 {
        t!("versions.snapshot_time_just_now").to_string()
    } else if diff < 3_600 {
        t!("versions.snapshot_time_minutes_ago", count = diff / 60).to_string()
    } else if diff < 86_400 {
        t!("versions.snapshot_time_hours_ago", count = diff / 3_600).to_string()
    } else {
        t!("versions.snapshot_time_days_ago", count = diff / 86_400).to_string()
    }
}

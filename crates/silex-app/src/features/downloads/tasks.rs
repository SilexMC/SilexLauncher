//! 并发下载任务队列与节流进度面板视图（总进度 / 速率 / 剩余文件 / 取消 / 失败重试）。

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Context, FontWeight, InteractiveElement, IntoElement, ParentElement,
    StatefulInteractiveElement, Styled, div, px,
};
use rust_i18n::t;

use crate::app::downloads::DownloadStoreState;
use crate::features::downloads::DownloadsPage;
use crate::features::downloads::loader::actions as loader_actions;
use crate::features::downloads::{
    DownloadCategory, DownloadTaskItem, DownloadTaskStage, DownloadTaskStatus,
    actions as download_actions,
};
use crate::ui::theme::{LayoutTokens, SilexTheme, ThemeTokens};
use crate::ui::widgets::{EmptyState, InlineHint, ProgressBar, ProgressTone, StatusBadge, Tone};

/// 渲染下载任务队列面板。
pub(crate) fn render_tasks_view(cx: &mut Context<DownloadsPage>) -> impl IntoElement {
    let tokens = SilexTheme::tokens(cx);
    let (has_finished, task_cards): (bool, Vec<gpui_kit::AnyElement>) = {
        let dl_entity = crate::features::downloads::DownloadStoreGlobal::entity(cx);
        let dl = dl_entity.read(cx);
        let has_finished = dl
            .tasks
            .iter()
            .any(|t| t.status != DownloadTaskStatus::Running);
        let cards = dl
            .tasks
            .iter()
            .enumerate()
            .map(|(idx, task)| render_task_card(idx, task, tokens).into_any_element())
            .collect();
        (has_finished, cards)
    };

    div()
        .id("dl-tasks-scroll")
        .flex_1()
        .min_h_0()
        .w_full()
        .overflow_y_scroll()
        .p(px(LayoutTokens::PAGE_PADDING))
        .flex()
        .flex_col()
        .gap(px(16.0))
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(12.0))
                        .child(
                            Button::new("dl-tasks-back")
                                .icon(IconName::ArrowLeft)
                                .label(t!("downloads.back_to_downloads").to_string())
                                .on_click(|_, _, cx| {
                                    let dl =
                                        crate::features::downloads::DownloadStoreGlobal::entity(cx);
                                    dl.update(cx, |s, cx| {
                                        s.set_category(DownloadCategory::Minecraft, cx);
                                    });
                                }),
                        )
                        .child(
                            div()
                                .text_size(px(18.0))
                                .font_weight(FontWeight::BOLD)
                                .text_color(tokens.text_strong)
                                .child(t!("downloads.active_tasks").to_string()),
                        ),
                )
                .when(has_finished, |row| {
                    row.child(
                        Button::new("dl-tasks-clear-finished")
                            .label(t!("downloads.clear_finished").to_string())
                            .on_click(|_, _, cx| {
                                let dl =
                                    crate::features::downloads::DownloadStoreGlobal::entity(cx);
                                dl.update(cx, DownloadStoreState::clear_finished_tasks);
                            }),
                    )
                }),
        )
        .child(if task_cards.is_empty() {
            div()
                .w_full()
                .py(px(48.0))
                .rounded(LayoutTokens::radius_card())
                .bg(tokens.surface_card)
                .border_1()
                .border_color(tokens.border_card)
                .child(
                    EmptyState::new(IconName::Download, t!("downloads.no_tasks").to_string())
                        .action(
                            Button::new("dl-tasks-browse-mc")
                                .primary()
                                .label(t!("downloads.cat_minecraft").to_string())
                                .on_click(|_, _, cx| {
                                    let dl =
                                        crate::features::downloads::DownloadStoreGlobal::entity(cx);
                                    dl.update(cx, |s, cx| {
                                        s.set_category(DownloadCategory::Minecraft, cx);
                                    });
                                }),
                        ),
                )
                .into_any_element()
        } else {
            div()
                .flex()
                .flex_col()
                .gap(px(12.0))
                .children(task_cards)
                .into_any_element()
        })
}

fn task_status_visuals(task: &DownloadTaskItem, pct: u32) -> (String, Tone, ProgressTone) {
    match task.status {
        DownloadTaskStatus::Running => (
            format!(
                "{pct}% · {}",
                download_actions::format_speed(task.speed_bytes_per_sec)
            ),
            Tone::Accent,
            ProgressTone::Accent,
        ),
        DownloadTaskStatus::Completed => (
            t!("downloads.stage_done").to_string(),
            Tone::Success,
            ProgressTone::Success,
        ),
        DownloadTaskStatus::Cancelled => (
            t!("downloads.status_cancelled").to_string(),
            Tone::Warning,
            ProgressTone::Warning,
        ),
        DownloadTaskStatus::Failed => (
            t!("downloads.status_failed").to_string(),
            Tone::Danger,
            ProgressTone::Warning,
        ),
    }
}

fn render_task_action(idx: usize, task: &DownloadTaskItem) -> impl IntoElement + use<> {
    match task.status {
        DownloadTaskStatus::Running => {
            let cancel_id = task.id.clone();
            Button::new(("dl-task-cancel", idx))
                .icon(IconName::X)
                .label(t!("downloads.cancel_task").to_string())
                .on_click(move |_, _, cx| {
                    let dl = crate::features::downloads::DownloadStoreGlobal::entity(cx);
                    dl.update(cx, |s, cx| s.cancel_task(&cancel_id, cx));
                })
                .into_any_element()
        }
        DownloadTaskStatus::Failed | DownloadTaskStatus::Cancelled if !task.is_community => {
            let retry_id = task.id.clone();
            Button::new(("dl-task-retry", idx))
                .primary()
                .label(t!("common.retry").to_string())
                .on_click(move |_, _, cx| {
                    let retry_spec = crate::features::downloads::DownloadStoreGlobal::entity(cx)
                        .read(cx)
                        .tasks
                        .iter()
                        .find(|t| t.id == retry_id)
                        .map(|t| {
                            (
                                t.version.clone(),
                                t.instance_name.clone(),
                                t.loader_selection.clone(),
                            )
                        });
                    if let Some((ver, name, sel)) = retry_spec {
                        loader_actions::start_combined_install(cx, ver, &name, sel);
                    }
                })
                .into_any_element()
        }
        DownloadTaskStatus::Completed
        | DownloadTaskStatus::Failed
        | DownloadTaskStatus::Cancelled => div().into_any_element(),
    }
}

fn render_task_card(
    idx: usize,
    task: &DownloadTaskItem,
    tokens: ThemeTokens,
) -> impl IntoElement + use<> {
    let ratio = task.progress_ratio();
    let pct = (ratio * 100.0).round() as u32;
    let remaining = task.remaining_files();
    let stage_base = match task.stage {
        DownloadTaskStage::FetchingManifest => t!("downloads.stage_manifest").to_string(),
        DownloadTaskStage::Metadata => t!("downloads.stage_metadata").to_string(),
        DownloadTaskStage::AssetIndex => t!("downloads.stage_assets").to_string(),
        DownloadTaskStage::DownloadingFiles => t!("downloads.stage_files").to_string(),
        DownloadTaskStage::InstallingLoader => t!("downloads.stage_loader").to_string(),
        DownloadTaskStage::RunningProcessor => t!("downloads.stage_processor").to_string(),
        DownloadTaskStage::InstallingContent => t!("downloads.stage_content").to_string(),
        DownloadTaskStage::Completed => t!("downloads.stage_done").to_string(),
    };
    let stage_text = match &task.stage_detail {
        Some(detail) if !detail.is_empty() => format!("{stage_base} · {detail}"),
        _ => stage_base,
    };
    let show_mc_sub = !task.is_community && task.instance_name != task.version;
    let loader_summary = task.loader_selection.summary_label();
    let (status_label, badge_tone, bar_tone) = task_status_visuals(task, pct);
    let action_btn = render_task_action(idx, task);

    div()
        .id(("dl-task-card", idx))
        .w_full()
        .p(px(16.0))
        .rounded(LayoutTokens::radius_card())
        .bg(tokens.surface_card)
        .border_1()
        .border_color(tokens.border_card)
        .shadow(tokens.shadow_card())
        .flex()
        .flex_col()
        .gap(px(10.0))
        .child(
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
                        .gap(px(10.0))
                        .child(
                            div()
                                .text_size(px(15.0))
                                .font_weight(FontWeight::BOLD)
                                .text_color(tokens.text_strong)
                                .child(task.instance_name.clone()),
                        )
                        .when(show_mc_sub, |row| {
                            row.child(
                                div()
                                    .text_size(px(12.0))
                                    .text_color(tokens.text_muted)
                                    .child(format!("MC {}", task.version)),
                            )
                        })
                        .when_some(loader_summary, |row, summary| {
                            row.child(StatusBadge::new(summary).tone(Tone::Info))
                        })
                        .child(StatusBadge::new(status_label).tone(badge_tone)),
                )
                .child(action_btn),
        )
        .child(ProgressBar::new(ratio).tone(bar_tone).height(6.0))
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .text_size(px(11.5))
                .text_color(tokens.text_muted)
                .child(stage_text)
                .child(if task.total_files > 0 {
                    format!(
                        "{}/{} · {}: {}",
                        task.completed_files,
                        task.total_files,
                        t!("downloads.remaining_files"),
                        remaining
                    )
                } else {
                    String::new()
                }),
        )
        .when_some(task.error.as_deref(), |col, err| {
            col.child(InlineHint::new(Tone::Danger, err.to_owned()))
        })
}

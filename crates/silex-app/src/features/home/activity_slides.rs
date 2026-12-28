//! 主页右下角灵动状态岛卡片渲染辅助函数。

use gpui_kit::{
    FontWeight, InteractiveElement, IntoElement, ParentElement, StatefulInteractiveElement, Styled,
    div, px,
};
use rust_i18n::t;
use silex_core::platform::memory::SystemMemoryInfo;

use crate::features::downloads::DownloadTaskStage;
use crate::features::instances::core::LaunchPhase;
use crate::features::session::cancel_or_kill_launch;
use crate::ui::theme::{LayoutTokens, ThemeTokens};
use crate::ui::widgets::{MemoryBar, MemorySegments, ProgressBar, ProgressTone};

/// 单张灵动状态岛卡片的数据快照。
pub(crate) enum ActivitySlide {
    Launch {
        phase: LaunchPhase,
        progress: f32,
        pid: Option<u32>,
        instance_name: String,
    },
    Download {
        label: String,
        ratio: f32,
        stage: DownloadTaskStage,
        stage_detail: Option<String>,
    },
    Memory {
        alloc_mb: u64,
        sys_memory: Option<SystemMemoryInfo>,
    },
}

/// 灵动状态岛点击导航动作。
#[derive(Clone)]
pub(crate) enum SlideAction {
    Logs,
    DownloadTasks,
    LaunchSettings,
}

/// 解析卡片点击目标。
pub(crate) fn slide_click_action(slide: &ActivitySlide) -> SlideAction {
    match slide {
        ActivitySlide::Launch { .. } => SlideAction::Logs,
        ActivitySlide::Download { .. } => SlideAction::DownloadTasks,
        ActivitySlide::Memory { .. } => SlideAction::LaunchSettings,
    }
}

/// 返回卡片标题与右上角元信息文本。
pub(crate) fn slide_header(slide: &ActivitySlide) -> (String, String) {
    match slide {
        ActivitySlide::Launch {
            phase,
            progress,
            pid,
            ..
        } => {
            if *phase == LaunchPhase::Running {
                let meta = pid
                    .map(|p| format!("PID {p}"))
                    .unwrap_or_else(|| "100%".to_owned());
                (t!("home.running").to_string(), meta)
            } else {
                let pct = (*progress * 100.0).round() as u32;
                (t!("home.launching").to_string(), format!("{pct}%"))
            }
        }
        ActivitySlide::Download { label, ratio, .. } => {
            let pct = (*ratio * 100.0).round() as u32;
            (
                format!("{} {}", t!("home.activity_download"), label),
                format!("{pct}%"),
            )
        }
        ActivitySlide::Memory { alloc_mb, .. } => (
            t!("home.activity_memory").to_string(),
            format!("{:.1} GB", *alloc_mb as f32 / 1024.0),
        ),
    }
}

/// 返回下载任务阶段对应的本地化文案。
pub(crate) fn download_stage_label(stage: DownloadTaskStage) -> String {
    match stage {
        DownloadTaskStage::FetchingManifest => t!("downloads.stage_manifest").to_string(),
        DownloadTaskStage::Metadata => t!("downloads.stage_metadata").to_string(),
        DownloadTaskStage::AssetIndex => t!("downloads.stage_assets").to_string(),
        DownloadTaskStage::DownloadingFiles => t!("downloads.stage_files").to_string(),
        DownloadTaskStage::InstallingLoader => t!("downloads.stage_loader").to_string(),
        DownloadTaskStage::RunningProcessor => t!("downloads.stage_processor").to_string(),
        DownloadTaskStage::InstallingContent => t!("downloads.stage_content").to_string(),
        DownloadTaskStage::Completed => t!("downloads.stage_done").to_string(),
    }
}

/// 渲染启动阶段卡片主体。
pub(crate) fn render_launch_slide(
    phase: LaunchPhase,
    progress: f32,
    instance_name: &str,
    tokens: ThemeTokens,
) -> impl IntoElement {
    let is_running = phase == LaunchPhase::Running;
    let status_text = match phase {
        LaunchPhase::Auth => t!("home.stage_auth").to_string(),
        LaunchPhase::Java => t!("home.stage_java").to_string(),
        LaunchPhase::Natives => t!("home.stage_natives").to_string(),
        LaunchPhase::Running => format!("{} {}", instance_name, t!("home.running")),
        LaunchPhase::Idle => String::new(),
    };
    let action_label = if is_running {
        t!("home.stop_short").to_string()
    } else {
        t!("common.cancel").to_string()
    };

    div()
        .flex()
        .flex_col()
        .gap(px(8.0))
        .child(
            ProgressBar::new(progress)
                .id("activity-launch-progress")
                .tone(if is_running {
                    ProgressTone::Success
                } else {
                    ProgressTone::Accent
                }),
        )
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .gap(px(8.0))
                .child(
                    div()
                        .text_size(px(11.5))
                        .text_color(if is_running {
                            tokens.status_success
                        } else {
                            tokens.text_secondary
                        })
                        .child(status_text),
                )
                .child(
                    div()
                        .id("home-activity-cancel-launch")
                        .px(px(6.0))
                        .py(px(2.0))
                        .rounded(LayoutTokens::radius_xs())
                        .text_size(px(11.5))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(tokens.status_danger)
                        .cursor_pointer()
                        .hover(move |s| s.bg(tokens.status_danger_bg))
                        .on_click(|_, _, cx| {
                            cx.stop_propagation();
                            cancel_or_kill_launch(cx);
                        })
                        .child(action_label),
                ),
        )
}

/// 渲染下载任务进度卡片主体。
pub(crate) fn render_download_slide(
    ratio: f32,
    stage: DownloadTaskStage,
    stage_detail: Option<&str>,
    tokens: ThemeTokens,
) -> impl IntoElement {
    let stage_text = match stage_detail {
        Some(detail) if !detail.is_empty() => format!("{} · {detail}", download_stage_label(stage)),
        _ => download_stage_label(stage),
    };
    div()
        .flex()
        .flex_col()
        .gap(px(8.0))
        .child(
            ProgressBar::new(ratio)
                .id("activity-dl-progress")
                .tone(ProgressTone::Accent),
        )
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .text_size(px(11.5))
                .child(div().text_color(tokens.text_secondary).child(stage_text))
                .child(
                    div()
                        .text_color(tokens.accent)
                        .font_weight(FontWeight::MEDIUM)
                        .child(t!("home.view_detail").to_string()),
                ),
        )
}

/// 渲染内存分配可视化卡片主体。
pub(crate) fn render_memory_slide(
    alloc_mb: u64,
    sys_memory: Option<SystemMemoryInfo>,
) -> impl IntoElement {
    let (segments, system_label, game_label, free_label) = if let Some(m) = sys_memory {
        let total_mb = m.total_mb;
        let sys_used_mb = m.used_mb();
        let game_bar_mb = alloc_mb.min(m.available_mb);
        let free_mb = total_mb
            .saturating_sub(sys_used_mb)
            .saturating_sub(game_bar_mb);
        (
            MemorySegments::from_mb(total_mb, sys_used_mb, game_bar_mb),
            format!(
                "{} {:.1} GB",
                t!("home.mem_system"),
                sys_used_mb as f32 / 1024.0
            ),
            format!("{} {:.1} GB", t!("home.mem_game"), alloc_mb as f32 / 1024.0),
            format!("{} {:.1} GB", t!("home.mem_free"), free_mb as f32 / 1024.0),
        )
    } else {
        (
            MemorySegments::from_mb(0, 0, 0),
            format!("{} -- GB", t!("home.mem_system")),
            format!("{} {:.1} GB", t!("home.mem_game"), alloc_mb as f32 / 1024.0),
            format!("{} -- GB", t!("home.mem_free")),
        )
    };

    div().child(MemoryBar::new(
        segments,
        system_label,
        game_label,
        free_label,
    ))
}

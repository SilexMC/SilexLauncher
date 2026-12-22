//! 主页右下角可滚轮轮替「灵动状态岛」（`home-memory-island`）。
//!
//! 根据当前运行状态动态组合卡片：启动进度 / 运行中下载任务 / 内存分配可视化，
//! 支持鼠标滚轮与指示点切换，点击直达对应详情视图。

use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, FontWeight, InteractiveElement, IntoElement, ParentElement, ScrollDelta,
    StatefulInteractiveElement, Styled, div, px,
};
use rust_i18n::t;
use silex_core::instance::DEFAULT_MAX_MEMORY_MB;

use crate::components::{MemoryBar, MemorySegments, ProgressBar, ProgressTone};
use crate::state::launch::{cancel_or_kill_launch, focus_log_window_or_toast};
use crate::state::{
    AppState, DownloadCategory, DownloadTaskStage, DownloadTaskStatus, LaunchPhase, NavRoute,
};
use crate::theme::{LayoutTokens, SilexTheme};

enum ActivitySlide {
    Launch {
        phase: LaunchPhase,
        progress: f32,
        pid: Option<u32>,
        instance_name: String,
    },
    Download {
        version: String,
        ratio: f32,
        stage: DownloadTaskStage,
    },
    Memory {
        alloc_mb: u64,
        active_instance_id: Option<String>,
    },
}

/// 渲染右下角灵动状态岛。
pub(crate) fn render_activity_island(cx: &App) -> impl IntoElement {
    let tokens = SilexTheme::tokens(cx);
    let app = cx.global::<AppState>();
    let versions = app.versions.read(cx);
    let downloads = app.downloads.read(cx);
    let logs = app.logs.read(cx);

    let active_inst = versions.active_instance();
    let active_id = active_inst.map(|i| i.id.clone());
    let active_name = active_id.clone().unwrap_or_default();
    let alloc_mb = u64::from(
        active_inst
            .and_then(|i| i.config.max_memory_mb)
            .unwrap_or(DEFAULT_MAX_MEMORY_MB),
    );

    let mut slides: Vec<ActivitySlide> = Vec::new();
    if versions.launch_phase != LaunchPhase::Idle {
        slides.push(ActivitySlide::Launch {
            phase: versions.launch_phase,
            progress: versions.launch_progress,
            pid: logs.running_pid,
            instance_name: active_name,
        });
    }
    for task in &downloads.tasks {
        if task.status == DownloadTaskStatus::Running {
            slides.push(ActivitySlide::Download {
                version: task.version.clone(),
                ratio: task.progress_ratio(),
                stage: task.stage,
            });
        }
    }
    slides.push(ActivitySlide::Memory {
        alloc_mb,
        active_instance_id: active_id,
    });

    let total = slides.len();
    let active_idx = app.home_activity_index % total;
    let slide = &slides[active_idx];

    let (title, meta) = slide_header(slide);
    let click_target = slide_click_action(slide);

    div()
        .id("home-activity-island")
        .px(px(16.0))
        .py(px(14.0))
        .bg(tokens.surface_card)
        .border_1()
        .border_color(tokens.border_card)
        .rounded(LayoutTokens::radius_card())
        .flex()
        .flex_col()
        .gap(px(10.0))
        .cursor_pointer()
        .hover(move |s| {
            s.border_color(tokens.border_strong)
                .bg(tokens.surface_card_elevated)
        })
        .on_scroll(move |event, _, cx| {
            if total > 1 {
                let dy: f32 = match event.delta {
                    ScrollDelta::Lines(pt) => pt.y,
                    ScrollDelta::Pixels(pt) => f32::from(pt.y),
                };
                if dy.abs() > f32::EPSILON {
                    let step = if dy < 0.0 { 1 } else { -1 };
                    AppState::cycle_home_activity(cx, step, total);
                }
            }
        })
        .on_click(move |_, _, cx| match &click_target {
            SlideAction::Logs => focus_log_window_or_toast(cx),
            SlideAction::DownloadTasks => {
                let dl = cx.global::<AppState>().downloads.clone();
                dl.update(cx, |s, cx| s.set_category(DownloadCategory::Tasks, cx));
                AppState::set_route(cx, NavRoute::Downloads);
            }
            SlideAction::InstanceMemory(Some(id)) => {
                let ver = cx.global::<AppState>().versions.clone();
                ver.update(cx, |s, cx| s.open_detail(id.clone(), cx));
                AppState::set_route(cx, NavRoute::Versions);
            }
            SlideAction::InstanceMemory(None) => {
                AppState::set_route(cx, NavRoute::Settings);
            }
        })
        .child(
            div()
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
                            div()
                                .text_size(px(12.5))
                                .font_weight(FontWeight::BOLD)
                                .text_color(tokens.text_strong)
                                .child(title),
                        )
                        .when(total > 1, |row| {
                            row.child(render_dots(cx, total, active_idx))
                        }),
                )
                .child(
                    div()
                        .text_size(px(11.5))
                        .text_color(tokens.text_muted)
                        .child(meta),
                ),
        )
        .child(render_slide_body(cx, slide))
}

#[derive(Clone)]
enum SlideAction {
    Logs,
    DownloadTasks,
    InstanceMemory(Option<String>),
}

fn slide_click_action(slide: &ActivitySlide) -> SlideAction {
    match slide {
        ActivitySlide::Launch { .. } => SlideAction::Logs,
        ActivitySlide::Download { .. } => SlideAction::DownloadTasks,
        ActivitySlide::Memory {
            active_instance_id, ..
        } => SlideAction::InstanceMemory(active_instance_id.clone()),
    }
}

fn slide_header(slide: &ActivitySlide) -> (String, String) {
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
        ActivitySlide::Download { version, ratio, .. } => {
            let pct = (*ratio * 100.0).round() as u32;
            (
                format!("{} {}", t!("home.activity_download"), version),
                format!("{pct}%"),
            )
        }
        ActivitySlide::Memory { alloc_mb, .. } => (
            t!("home.activity_memory").to_string(),
            format!("{:.1} GB", *alloc_mb as f32 / 1024.0),
        ),
    }
}

fn render_dots(cx: &App, total: usize, active_idx: usize) -> impl IntoElement {
    let tokens = SilexTheme::tokens(cx);
    div()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(4.0))
        .children((0..total).map(|idx| {
            let is_active = idx == active_idx;
            div()
                .id(("activity-dot", idx))
                .h(px(6.0))
                .w(px(if is_active { 14.0 } else { 6.0 }))
                .rounded(LayoutTokens::radius_pill())
                .bg(if is_active {
                    tokens.accent
                } else {
                    tokens.border_strong
                })
                .cursor_pointer()
                .on_click(move |_, _, cx| {
                    cx.stop_propagation();
                    AppState::set_home_activity_index(cx, idx);
                })
        }))
}

fn render_slide_body(cx: &App, slide: &ActivitySlide) -> impl IntoElement {
    let tokens = SilexTheme::tokens(cx);
    match slide {
        ActivitySlide::Launch {
            phase,
            progress,
            instance_name,
            ..
        } => {
            let is_running = *phase == LaunchPhase::Running;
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
                .child(ProgressBar::new(*progress).tone(if is_running {
                    ProgressTone::Success
                } else {
                    ProgressTone::Accent
                }))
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
        ActivitySlide::Download { ratio, stage, .. } => {
            let stage_label = match stage {
                DownloadTaskStage::FetchingManifest => t!("downloads.latest").to_string(),
                DownloadTaskStage::Metadata | DownloadTaskStage::AssetIndex => {
                    t!("common.loading").to_string()
                }
                DownloadTaskStage::DownloadingFiles => {
                    t!("downloads.downloading_short").to_string()
                }
                DownloadTaskStage::Completed => t!("downloads.installed").to_string(),
            };
            div()
                .flex()
                .flex_col()
                .gap(px(8.0))
                .child(ProgressBar::new(*ratio).tone(ProgressTone::Accent))
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .text_size(px(11.5))
                        .child(div().text_color(tokens.text_secondary).child(stage_label))
                        .child(
                            div()
                                .text_color(tokens.accent)
                                .font_weight(FontWeight::MEDIUM)
                                .child(t!("home.view_detail").to_string()),
                        ),
                )
        }
        ActivitySlide::Memory { alloc_mb, .. } => {
            let total_mb = 16_384_u64.max(alloc_mb.saturating_mul(2));
            let sys_used_mb = total_mb / 3;
            let free_mb = total_mb
                .saturating_sub(sys_used_mb)
                .saturating_sub(*alloc_mb);
            let segments = MemorySegments::from_mb(total_mb, sys_used_mb, *alloc_mb);

            div().child(MemoryBar::new(
                segments,
                format!(
                    "{} {:.1} GB",
                    t!("home.mem_system"),
                    sys_used_mb as f32 / 1024.0
                ),
                format!(
                    "{} {:.1} GB",
                    t!("home.mem_game"),
                    *alloc_mb as f32 / 1024.0
                ),
                format!("{} {:.1} GB", t!("home.mem_free"), free_mb as f32 / 1024.0),
            ))
        }
    }
}

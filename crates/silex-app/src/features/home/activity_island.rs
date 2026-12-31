//! 主页右下角可滚轮轮替「灵动状态岛」（`home-memory-island`）。
//!
//! 根据当前运行状态动态组合卡片：启动进度 / 运行中下载任务 / 内存分配可视化，
//! 支持鼠标滚轮与指示点切换，点击直达对应详情视图。

use std::time::Duration;

use crate::app::downloads::{DownloadCategory, DownloadTaskStatus};
use crate::app::{AppState, NavRoute};
use crate::features::home::activity_slides::{
    ActivitySlide, SlideAction, render_download_slide, render_launch_slide, render_memory_slide,
    slide_click_action, slide_header,
};
use crate::features::instances::core::LaunchPhase;
use crate::features::session::{LogStoreGlobal, focus_log_window_or_toast};
use crate::features::settings::SettingsSection;
use crate::ui::theme::{LayoutTokens, SilexTheme};
use crate::ui::widgets::motion::{EntranceMotion, keyed_entrance};
use gpui_kit::base::{Spring, spring};
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, FontWeight, InteractiveElement, IntoElement, ParentElement, ScrollDelta,
    StatefulInteractiveElement, Styled, Window, div, px,
};

/// 渲染右下角灵动状态岛。
pub(crate) fn render_activity_island(window: &mut Window, cx: &mut App) -> impl IntoElement {
    let tokens = SilexTheme::tokens(cx);
    let slides = collect_activity_slides(cx);
    let total = slides.len();
    let active_idx = cx.global::<AppState>().home_activity_index % total;
    let slide = &slides[active_idx];
    let (title, meta) = slide_header(slide);
    let click_target = slide_click_action(slide);
    let (slide_opacity, slide_offset_y) = keyed_entrance(
        "home-activity-slide",
        active_idx,
        EntranceMotion::new(6.0, 200),
        window,
        cx,
    );

    div()
        .id("home-activity-island")
        .px(px(16.0))
        .py(px(14.0))
        .bg(tokens.surface_card)
        .border_1()
        .border_color(tokens.border_card)
        .rounded(LayoutTokens::radius_card())
        .shadow(tokens.shadow_card())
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
        .on_click(move |_, _, cx| dispatch_slide_click(&click_target, cx))
        .child(render_island_header(
            window, cx, title, meta, total, active_idx,
        ))
        .child(
            div()
                .opacity(slide_opacity)
                .mt(slide_offset_y)
                .child(render_slide_body(cx, slide)),
        )
}

fn collect_activity_slides(cx: &mut App) -> Vec<ActivitySlide> {
    let logs_entity = LogStoreGlobal::entity(cx);
    let downloads_entity = crate::app::downloads::DownloadStoreGlobal::entity(cx);
    let sys_memory = AppState::cached_system_memory(cx);
    let app = cx.global::<AppState>();
    let versions = crate::features::instances::InstanceStoreGlobal::entity(cx).read(cx);
    let downloads = downloads_entity.read(cx);
    let logs = logs_entity.read(cx);

    let active_inst = versions.active_instance();
    let alloc_mb = u64::from(AppState::resolve_effective_max_memory_mb(
        active_inst.and_then(|i| i.manifest.overrides.max_memory_mb),
        &app.config.launch,
        sys_memory,
    ));

    let mut slides = Vec::new();
    if versions.launch_phase != LaunchPhase::Idle {
        slides.push(ActivitySlide::Launch {
            phase: versions.launch_phase,
            progress: versions.launch_progress,
            pid: logs.running_pid,
            instance_name: active_inst
                .map(|i| i.manifest.name.clone())
                .unwrap_or_default(),
        });
    }
    for task in &downloads.tasks {
        if task.status == DownloadTaskStatus::Running {
            slides.push(ActivitySlide::Download {
                label: task.instance_name.clone(),
                ratio: task.progress_ratio(),
                stage: task.stage,
                stage_detail: task.stage_detail.clone(),
            });
        }
    }
    slides.push(ActivitySlide::Memory {
        alloc_mb,
        sys_memory,
    });
    slides
}

fn dispatch_slide_click(target: &SlideAction, cx: &mut App) {
    match target {
        SlideAction::Logs => focus_log_window_or_toast(cx),
        SlideAction::DownloadTasks => {
            let dl = crate::app::downloads::DownloadStoreGlobal::entity(cx);
            dl.update(cx, |s, cx| s.set_category(DownloadCategory::Tasks, cx));
            AppState::set_route(cx, NavRoute::Downloads);
        }
        SlideAction::LaunchSettings => {
            AppState::open_settings_section(cx, SettingsSection::Performance);
        }
    }
}

fn render_island_header(
    window: &mut Window,
    cx: &mut App,
    title: String,
    meta: String,
    total: usize,
    active_idx: usize,
) -> impl IntoElement {
    let tokens = SilexTheme::tokens(cx);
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
                    row.child(render_dots(window, cx, total, active_idx))
                }),
        )
        .child(
            div()
                .font_family(cx.theme().mono_font_family.clone())
                .text_size(px(11.5))
                .text_color(tokens.text_muted)
                .child(meta),
        )
}

fn render_dots(
    window: &mut Window,
    cx: &mut App,
    total: usize,
    active_idx: usize,
) -> impl IntoElement {
    let tokens = SilexTheme::tokens(cx);
    let dots: Vec<_> = (0..total)
        .map(|idx| {
            let is_active = idx == active_idx;
            let dot_w_id: gpui_kit::SharedString = format!("activity-dot-w-{idx}").into();
            let dot_w = spring(
                dot_w_id,
                if is_active { 14.0_f32 } else { 6.0_f32 },
                Spring::new(Duration::from_millis(240)).with_damping(0.76),
                window,
                cx,
            )
            .max(6.0);
            div()
                .id(("activity-dot", idx))
                .h(px(6.0))
                .w(px(dot_w))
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
        })
        .collect();
    div()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(4.0))
        .children(dots)
}

fn render_slide_body(cx: &App, slide: &ActivitySlide) -> impl IntoElement {
    let tokens = SilexTheme::tokens(cx);
    match slide {
        ActivitySlide::Launch {
            phase,
            progress,
            instance_name,
            ..
        } => render_launch_slide(*phase, *progress, instance_name, tokens).into_any_element(),
        ActivitySlide::Download {
            ratio,
            stage,
            stage_detail,
            ..
        } => render_download_slide(*ratio, *stage, stage_detail.as_deref(), tokens)
            .into_any_element(),
        ActivitySlide::Memory {
            alloc_mb,
            sys_memory,
        } => render_memory_slide(*alloc_mb, *sys_memory).into_any_element(),
    }
}

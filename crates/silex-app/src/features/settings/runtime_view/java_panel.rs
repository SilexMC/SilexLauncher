//! 设置页「Java」分区的托管运行时一键下载卡片视图，复用全局共享下载任务队列。

use gpui_kit::component::Disableable as _;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::select::Select;
use gpui_kit::{
    Context, Div, FontWeight, Hsla, IntoElement, ParentElement, Styled, Window, div, px,
};
use rust_i18n::t;
use silex_core::java::{JavaInstallation, is_managed_runtime_path, recommended_downloadable_javas};

use crate::features::downloads::DownloadTaskStatus;
use crate::features::settings::SettingsPage;
use crate::features::settings::performance::collapsible_card;
use crate::features::settings::runtime_view::java_tasks::{
    has_active_java_download, java_task_prefix, trigger_java_download,
};
use crate::ui::theme::{SilexTheme, ThemeTokens};
use crate::ui::widgets::ProgressBar;
use crate::ui::widgets::motion::cascade_row_entrance;

fn h_row(gap: f32) -> Div {
    div().flex().flex_row().items_center().gap(px(gap))
}

fn v_col(gap: f32) -> Div {
    div().flex().flex_col().gap(px(gap))
}

fn text_span(text: String, size: f32, weight: FontWeight, color: Hsla) -> Div {
    div()
        .text_size(px(size))
        .font_weight(weight)
        .text_color(color)
        .child(text)
}

fn badge(text: String, bg: Hsla, fg: Hsla) -> Div {
    div()
        .px(px(7.0))
        .py(px(2.0))
        .rounded(px(6.0))
        .bg(bg)
        .text_size(px(11.0))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(fg)
        .child(text)
}

fn java_desc_for_major(major: u32) -> String {
    match major {
        25 => t!("settings.java_desc_25").to_string(),
        21 => t!("settings.java_desc_21").to_string(),
        17 => t!("settings.java_desc_17").to_string(),
        8 => t!("settings.java_desc_8").to_string(),
        _ => format!("Java {major} Runtime"),
    }
}

fn format_speed(bytes_per_sec: u64) -> String {
    if bytes_per_sec >= 1024 * 1024 {
        format!("{:.1} MB/s", bytes_per_sec as f64 / (1024.0 * 1024.0))
    } else if bytes_per_sec >= 1024 {
        format!("{:.0} KB/s", bytes_per_sec as f64 / 1024.0)
    } else {
        String::new()
    }
}

/// 渲染常驻可折叠的「下载托管 Java 运行时」卡片（默认折叠，展开显示下载源与版本列表）。
pub(super) fn render_java_download_card(
    page: &SettingsPage,
    javas: &[JavaInstallation],
    runtimes_dir: &std::path::Path,
    window: &mut Window,
    cx: &mut Context<SettingsPage>,
) -> impl IntoElement {
    let tokens = SilexTheme::tokens(cx);
    let any_downloading = has_active_java_download(cx);
    let highlighted = page.java_highlighted_major;
    let downloads_entity = crate::features::downloads::DownloadStoreGlobal::entity(cx);
    let is_open = page.java_download_open;

    let rows: Vec<_> = recommended_downloadable_javas()
        .iter()
        .enumerate()
        .map(|(idx, spec)| {
            let major = spec.major_version;
            let is_managed = javas.iter().any(|j| {
                j.major_version == major && is_managed_runtime_path(runtimes_dir, &j.executable)
            });
            let is_installed = javas.iter().any(|j| j.major_version == major);
            let is_required = highlighted == Some(major);
            let prefix = java_task_prefix(major);
            let active_task = downloads_entity
                .read(cx)
                .tasks
                .iter()
                .find(|task| {
                    task.status == DownloadTaskStatus::Running && task.id.starts_with(&prefix)
                })
                .map(|task| {
                    (
                        task.id.clone(),
                        task.progress_ratio(),
                        task.stage_detail.clone(),
                        task.speed_bytes_per_sec,
                    )
                });

            let (row_opacity, row_offset_y) =
                cascade_row_entrance("set-java-dl-row", is_open, idx, 32, 8.0, window, cx);

            render_download_row(
                major,
                is_managed,
                is_installed,
                is_required,
                active_task,
                any_downloading,
                tokens,
                cx,
            )
            .opacity(row_opacity)
            .mt(row_offset_y)
        })
        .collect();

    let entity = cx.entity().clone();

    collapsible_card(
        "set-java-download-toggle",
        t!("settings.java_download_card_title").to_string(),
        is_open,
        440.0,
        tokens,
        window,
        cx,
        move |_, _, cx| {
            entity.update(cx, |this, cx| {
                this.java_download_open = !this.java_download_open;
                if !this.java_download_open {
                    this.java_highlighted_major = None;
                }
                cx.notify();
            });
        },
        v_col(12.0)
            .px(px(18.0))
            .pb(px(18.0))
            .pt(px(14.0))
            .border_t_1()
            .border_color(tokens.border_subtle)
            .child(
                h_row(12.0)
                    .w_full()
                    .justify_between()
                    .child(text_span(
                        t!("settings.java_download_source_label").to_string(),
                        13.0,
                        FontWeight::MEDIUM,
                        tokens.text_secondary,
                    ))
                    .child(
                        div()
                            .w(px(230.0))
                            .flex_shrink_0()
                            .child(Select::new(&page.java_source_select).w_full()),
                    ),
            )
            .child(v_col(8.0).children(rows)),
    )
}

#[allow(clippy::too_many_arguments)]
fn render_download_row(
    major: u32,
    is_managed: bool,
    is_installed: bool,
    is_required: bool,
    active_task: Option<(String, f32, Option<String>, u64)>,
    any_downloading: bool,
    tokens: ThemeTokens,
    cx: &mut Context<SettingsPage>,
) -> Div {
    let page_entity = cx.entity().clone();
    let mut title_row = h_row(8.0).child(text_span(
        format!("Java {major}"),
        13.5,
        FontWeight::BOLD,
        tokens.text_strong,
    ));

    if is_required {
        title_row = title_row.child(badge(
            t!("settings.java_badge_required").to_string(),
            tokens.status_danger_bg,
            tokens.status_danger,
        ));
    }
    if is_managed {
        title_row = title_row.child(badge(
            t!("settings.java_badge_managed").to_string(),
            tokens.accent_soft,
            tokens.accent,
        ));
    } else if is_installed {
        title_row = title_row.child(badge(
            t!("settings.java_badge_installed").to_string(),
            tokens.surface_card_elevated,
            tokens.text_secondary,
        ));
    }

    let action_btn = if let Some((ref task_id, _, _, _)) = active_task {
        let cancel_id = task_id.clone();
        Button::new(("set-java-dl-cancel", major as usize))
            .label(t!("settings.java_action_cancel").to_string())
            .on_click(move |_, _, cx| {
                let downloads = crate::features::downloads::DownloadStoreGlobal::entity(cx);
                downloads.update(cx, |s, cx| s.cancel_task(&cancel_id, cx));
            })
    } else {
        let entity = page_entity.clone();
        let label = if is_managed {
            t!("settings.java_action_redownload").to_string()
        } else {
            t!("settings.java_action_download").to_string()
        };
        let mut btn = Button::new(("set-java-dl-start", major as usize))
            .label(label)
            .disabled(any_downloading)
            .on_click(move |_, _, cx| {
                trigger_java_download(entity.clone(), major, cx);
            });
        if is_required || !is_installed {
            btn = btn.primary();
        }
        btn
    };

    let mut card = v_col(8.0)
        .w_full()
        .px(px(14.0))
        .py(px(12.0))
        .rounded(px(10.0))
        .bg(if is_required {
            tokens.accent_soft
        } else {
            tokens.surface_item
        })
        .border_1()
        .border_color(if is_required {
            tokens.accent
        } else {
            tokens.border_subtle
        })
        .child(
            h_row(12.0)
                .w_full()
                .justify_between()
                .child(v_col(3.0).child(title_row).child(text_span(
                    java_desc_for_major(major),
                    12.0,
                    FontWeight::NORMAL,
                    tokens.text_secondary,
                )))
                .child(action_btn),
        );

    if let Some((_, ratio, detail, speed)) = active_task {
        let pct = (ratio * 100.0).round().clamp(0.0, 100.0) as u32;
        let speed_txt = format_speed(speed);
        let status_line = match (detail, speed_txt.is_empty()) {
            (Some(d), _) => format!("{d} ({pct}%)"),
            (None, false) => format!(
                "{} {pct}% · {speed_txt}",
                t!("settings.java_phase_downloading")
            ),
            (None, true) => format!("{} {pct}%", t!("settings.java_phase_downloading")),
        };
        card = card.child(
            v_col(4.0)
                .w_full()
                .child(
                    ProgressBar::new(ratio)
                        .id(("set-java-dl-bar", major as usize))
                        .height(5.0),
                )
                .child(text_span(
                    status_line,
                    11.5,
                    FontWeight::NORMAL,
                    tokens.text_secondary,
                )),
        );
    }

    card
}

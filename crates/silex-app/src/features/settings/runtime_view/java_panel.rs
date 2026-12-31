//! 设置页「Java」分区的托管运行时一键下载卡片视图，复用全局共享下载任务队列。

use gpui_kit::component::Disableable as _;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::select::Select;
use gpui_kit::{
    Context, Div, FontWeight, Hsla, IntoElement, ParentElement, Styled, Window, div, px,
};
use rust_i18n::t;
use silex_core::java::{JavaInstallation, is_managed_runtime_path, recommended_downloadable_javas};

use crate::app::downloads::DownloadTaskStatus;
use crate::features::settings::SettingsPage;
use crate::features::settings::performance::{
    CollapsibleCardSpec, collapsible_card, h_row, text_span, v_col,
};
use crate::features::settings::runtime_view::java_tasks::{
    has_active_java_download, java_task_prefix, trigger_java_download,
};
use crate::ui::theme::{SilexTheme, ThemeTokens};
use crate::ui::widgets::ProgressBar;
use crate::ui::widgets::motion::{CascadeMotion, cascade_row_entrance};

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

/// 进行中的托管 Java 下载任务渲染快照。
struct ActiveJavaTask {
    task_id: String,
    ratio: f32,
    detail: Option<String>,
    speed: u64,
}

/// 托管 Java 主版本当前的本地安装状态。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum JavaInstallStatus {
    /// 未安装任何对应主版本。
    NotInstalled,
    /// 系统已有外部 Java，但非启动器托管。
    SystemInstalled,
    /// 已安装启动器托管运行时。
    Managed,
}

/// 单行托管 Java 下载项的渲染快照。
struct JavaDownloadRowSpec {
    major: u32,
    install_status: JavaInstallStatus,
    is_required: bool,
    active_task: Option<ActiveJavaTask>,
    any_downloading: bool,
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
    let highlighted = page.java.java_highlighted_major;
    let downloads_entity = crate::app::downloads::DownloadStoreGlobal::entity(cx);
    let is_open = page.java.java_download_open;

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
                .map(|task| ActiveJavaTask {
                    task_id: task.id.clone(),
                    ratio: task.progress_ratio(),
                    detail: task.stage_detail.clone(),
                    speed: task.speed_bytes_per_sec,
                });

            let (row_opacity, row_offset_y) = cascade_row_entrance(
                "set-java-dl-row",
                is_open,
                idx,
                CascadeMotion::new(32, 8.0),
                window,
                cx,
            );

            let install_status = if is_managed {
                JavaInstallStatus::Managed
            } else if is_installed {
                JavaInstallStatus::SystemInstalled
            } else {
                JavaInstallStatus::NotInstalled
            };

            render_download_row(
                JavaDownloadRowSpec {
                    major,
                    install_status,
                    is_required,
                    active_task,
                    any_downloading,
                },
                tokens,
                cx,
            )
            .opacity(row_opacity)
            .mt(row_offset_y)
        })
        .collect();

    let entity = cx.entity();

    collapsible_card(
        CollapsibleCardSpec {
            toggle_id: "set-java-download-toggle",
            title: t!("settings.java_download_card_title").to_string(),
            open: is_open,
            max_body_h: 440.0,
            tokens,
        },
        window,
        cx,
        move |_, _, cx| {
            entity.update(cx, |this, cx| {
                this.java.java_download_open = !this.java.java_download_open;
                if !this.java.java_download_open {
                    this.java.java_highlighted_major = None;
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
                            .child(Select::new(&page.java.java_source_select).w_full()),
                    ),
            )
            .child(v_col(8.0).children(rows)),
    )
}

fn render_download_row(
    spec: JavaDownloadRowSpec,
    tokens: ThemeTokens,
    cx: &mut Context<SettingsPage>,
) -> Div {
    let JavaDownloadRowSpec {
        major,
        install_status,
        is_required,
        active_task,
        any_downloading,
    } = spec;
    let is_managed = install_status == JavaInstallStatus::Managed;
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
    match install_status {
        JavaInstallStatus::Managed => {
            title_row = title_row.child(badge(
                t!("settings.java_badge_managed").to_string(),
                tokens.accent_soft,
                tokens.accent,
            ));
        }
        JavaInstallStatus::SystemInstalled => {
            title_row = title_row.child(badge(
                t!("settings.java_badge_installed").to_string(),
                tokens.surface_card_elevated,
                tokens.text_secondary,
            ));
        }
        JavaInstallStatus::NotInstalled => {}
    }

    let (action_btn, progress_info) = match active_task {
        Some(ActiveJavaTask {
            task_id,
            ratio,
            detail,
            speed,
        }) => {
            let btn = Button::new(("set-java-dl-cancel", major as usize))
                .label(t!("settings.java_action_cancel").to_string())
                .on_click(move |_, _, cx| {
                    let downloads = crate::app::downloads::DownloadStoreGlobal::entity(cx);
                    downloads.update(cx, |s, cx| s.cancel_task(&task_id, cx));
                });
            (btn, Some((ratio, detail, speed)))
        }
        None => {
            let label = if is_managed {
                t!("settings.java_action_redownload").to_string()
            } else {
                t!("settings.java_action_download").to_string()
            };
            let mut btn = Button::new(("set-java-dl-start", major as usize))
                .label(label)
                .disabled(any_downloading)
                .on_click(cx.listener(move |_, _, _, cx| {
                    let entity = cx.entity();
                    trigger_java_download(entity, major, cx);
                }));
            if is_required || install_status == JavaInstallStatus::NotInstalled {
                btn = btn.primary();
            }
            (btn, None)
        }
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

    if let Some((ratio, detail, speed)) = progress_info {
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

//! 托管 Java 运行时下载与卸载的后台 Tokio 异步任务编排。

use std::path::PathBuf;
use std::sync::Arc;

use gpui_kit::{App, AsyncApp, Context};
use rust_i18n::t;
use silex_core::CoreError;
use silex_core::java::{
    JavaInstallPhase, JavaInstallProgress, install_managed_java, remove_managed_runtime,
};
use silex_core::net::{DefaultMirrorProvider, MirrorProvider};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use crate::app::downloads::{DownloadTaskItem, DownloadTaskStage, DownloadTaskStatus};
use crate::app::{AppState, ToastKind};
use crate::features::instances::core::InstanceStoreState;
use crate::features::settings::SettingsPage;
use crate::infra::runtime::TokioRuntime;

const JAVA_TASK_ID_PREFIX: &str = "java-runtime-";

pub(super) fn java_task_prefix(major: u32) -> String {
    format!("{JAVA_TASK_ID_PREFIX}{major}-")
}

/// 返回全局下载任务队列中是否正在进行任意托管 Java 下载。
pub(super) fn has_active_java_download(cx: &App) -> bool {
    crate::app::downloads::DownloadStoreGlobal::entity(cx)
        .read(cx)
        .tasks
        .iter()
        .any(|task| {
            task.status == DownloadTaskStatus::Running && task.id.starts_with(JAVA_TASK_ID_PREFIX)
        })
}

fn stage_detail_for_phase(phase: JavaInstallPhase) -> Option<String> {
    match phase {
        JavaInstallPhase::FetchingManifest => Some(t!("settings.java_phase_fetching").to_string()),
        JavaInstallPhase::Downloading => None,
        JavaInstallPhase::Extracting => Some(t!("settings.java_phase_extracting").to_string()),
        JavaInstallPhase::Verifying => Some(t!("settings.java_phase_verifying").to_string()),
    }
}

/// 触发指定主版本的托管 Java 后台下载任务，并登记至全局共享下载队列。
pub(super) fn trigger_java_download(
    page: &mut SettingsPage,
    major_version: u32,
    cx: &mut Context<SettingsPage>,
) {
    if has_active_java_download(cx) {
        return;
    }
    let source = page.java.java_download_source;

    let (client, mirror, mirror_policy, runtimes_dir, downloads) = {
        let app = cx.global::<AppState>();
        let mirror: Arc<dyn MirrorProvider> =
            Arc::new(DefaultMirrorProvider::from_app_config(&app.config));
        let runtimes_dir = app.config.storage_layout().shared_runtimes_dir();
        (
            app.http_client(),
            mirror,
            app.config.mirror.clone(),
            runtimes_dir,
            crate::app::downloads::DownloadStoreGlobal::entity(cx),
        )
    };

    let task_id = format!("{}{}", java_task_prefix(major_version), Uuid::new_v4());
    let cancel_for_task = downloads.update(cx, |s, cx| {
        let token = CancellationToken::new();
        let mut item = DownloadTaskItem::new_running(
            task_id.clone(),
            format!("Java {major_version}"),
            token.clone(),
        );
        item.stage = DownloadTaskStage::FetchingManifest;
        item.stage_detail = Some(t!("settings.java_phase_fetching").to_string());
        s.tasks.insert(0, item);
        cx.notify();
        token
    });

    let (tx, mut rx) = mpsc::unbounded_channel::<JavaInstallProgress>();
    let downloads_for_prog = downloads.clone();
    let task_id_for_prog = task_id.clone();
    cx.spawn(async move |_, cx| {
        while let Some(prog) = rx.recv().await {
            let detail = stage_detail_for_phase(prog.phase);
            cx.update(|cx| {
                downloads_for_prog.update(cx, |s, cx| {
                    if let Some(task) = s.tasks.iter_mut().find(|item| item.id == task_id_for_prog)
                    {
                        task.stage = match prog.phase {
                            JavaInstallPhase::FetchingManifest => {
                                DownloadTaskStage::FetchingManifest
                            }
                            JavaInstallPhase::Downloading => DownloadTaskStage::DownloadingFiles,
                            JavaInstallPhase::Extracting | JavaInstallPhase::Verifying => {
                                DownloadTaskStage::InstallingContent
                            }
                        };
                        task.stage_detail = detail;
                        task.completed_files = prog.completed_files;
                        task.total_files = prog.total_files;
                        task.downloaded_bytes = prog.downloaded_bytes;
                        task.total_bytes = prog.total_bytes;
                        task.refresh_speed();
                        cx.notify();
                    }
                });
            });
        }
    })
    .detach();

    let cb = Arc::new(move |prog: JavaInstallProgress| {
        if let Err(err) = tx.send(prog) {
            tracing::debug!(error = %err, "Java 安装进度通道已关闭");
        }
    });

    let Some(task) = TokioRuntime::spawn(cx, async move {
        install_managed_java(silex_core::java::ManagedJavaInstallRequest {
            major_version,
            source,
            runtimes_dir: &runtimes_dir,
            client: &client,
            mirror,
            mirror_policy: &mirror_policy,
            cancel: cancel_for_task,
            progress: Some(cb),
        })
        .await
    }) else {
        downloads.update(cx, |s, cx| {
            s.fail_task(
                &task_id,
                t!("settings.update_runtime_unavailable").to_string(),
                cx,
            );
        });
        return;
    };

    cx.spawn(async move |this, cx| {
        let outcome = task.await;
        match outcome {
            Ok(Ok(_install)) => {
                cx.update(|cx| {
                    downloads.update(cx, |s, cx| s.complete_task(&task_id, cx));
                });
                if let Err(err) = this.update(cx, |s, cx| {
                    if s.java.java_highlighted_major == Some(major_version) {
                        s.java.java_highlighted_major = None;
                        cx.notify();
                    }
                }) {
                    tracing::debug!(
                        %err,
                        "settings page dropped before Java download highlight clear"
                    );
                }
                cx.update(|cx| {
                    let instances = crate::features::instances::InstanceStoreGlobal::entity(cx);
                    instances.update(cx, InstanceStoreState::refresh_javas);
                    AppState::push_toast(
                        cx,
                        ToastKind::Success,
                        t!("settings.java_download_success", major = major_version).to_string(),
                    );
                });
            }
            Ok(Err(CoreError::Cancelled)) => {
                cx.update(|cx| {
                    downloads.update(cx, |s, cx| s.cancel_task(&task_id, cx));
                    AppState::push_toast(
                        cx,
                        ToastKind::Info,
                        t!("settings.java_download_cancelled", major = major_version).to_string(),
                    );
                });
            }
            Ok(Err(err)) => {
                tracing::warn!(major_version, %err, "managed Java download failed");
                cx.update(|cx| {
                    downloads.update(cx, |s, cx| s.fail_task(&task_id, err.to_string(), cx));
                    AppState::push_toast(
                        cx,
                        ToastKind::Error,
                        format!(
                            "{}: {err}",
                            t!("settings.java_download_failed", major = major_version)
                        ),
                    );
                });
            }
            Err(err) => {
                cx.update(|cx| {
                    downloads.update(cx, |s, cx| s.fail_task(&task_id, err.to_string(), cx));
                    AppState::push_toast(
                        cx,
                        ToastKind::Error,
                        format!(
                            "{}: {err}",
                            t!("settings.java_download_failed", major = major_version)
                        ),
                    );
                });
            }
        }
    })
    .detach();
}

/// 卸载指定托管 Java 运行时目录并刷新列表。
pub(super) fn trigger_remove_managed_java(executable: PathBuf, major_version: u32, cx: &mut App) {
    let runtimes_dir = cx
        .global::<AppState>()
        .config
        .storage_layout()
        .shared_runtimes_dir();

    let Some(task) = TokioRuntime::spawn(cx, async move {
        tokio::task::spawn_blocking(move || remove_managed_runtime(&runtimes_dir, &executable))
            .await
    }) else {
        return;
    };

    cx.spawn(async move |cx: &mut AsyncApp| {
        let outcome = task.await;
        cx.update(|cx| match outcome {
            Ok(Ok(Ok(true))) => {
                let instances = crate::features::instances::InstanceStoreGlobal::entity(cx);
                instances.update(cx, InstanceStoreState::refresh_javas);
                AppState::push_toast(
                    cx,
                    ToastKind::Info,
                    t!("settings.java_removed_toast", major = major_version).to_string(),
                );
            }
            Ok(Ok(Ok(false))) => {}
            Ok(Ok(Err(err))) => {
                AppState::push_toast(
                    cx,
                    ToastKind::Error,
                    format!("{}: {err}", t!("settings.java_remove_failed")),
                );
            }
            Ok(Err(err)) | Err(err) => {
                AppState::push_toast(
                    cx,
                    ToastKind::Error,
                    format!("{}: {err}", t!("settings.java_remove_failed")),
                );
            }
        });
    })
    .detach();
}

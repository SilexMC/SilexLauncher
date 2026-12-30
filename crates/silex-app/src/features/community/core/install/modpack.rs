//! 在线 `.mrpack` 整合包下载安装与本地整合包导入执行器。

use std::path::PathBuf;
use std::sync::Arc;

use gpui_kit::{App, AsyncApp};
use rust_i18n::t;
use silex_content::modpack::{
    MrpackImportOptions, MrpackImportProgress, import_mrpack_with_progress,
};
use silex_content::modrinth::ProjectVersion;
use silex_content::store::ResourceManager;
use silex_core::net::{
    DownloadProgressEvent, DownloadTask, Downloader, DownloaderConfig, ExpectedHash,
    MirrorProvider, ResourceKind as NetResourceKind,
};
use uuid::Uuid;

use crate::app::downloads::{
    ContentTaskSpec, DownloadStoreGlobal, DownloadTaskStage, InstallTaskEvent,
};
use crate::app::{AppState, ToastKind};
use crate::features::community::CommunityStoreGlobal;
use crate::features::community::core::install::exec::spawn_task_event_pump;
use crate::infra::runtime::TokioRuntime;
use crate::infra::runtime::throttle::{ThrottledSender, throttled_channel};

fn emit_mrpack_progress(
    tx: &ThrottledSender<InstallTaskEvent>,
    ev: MrpackImportProgress,
    extracting_label: &str,
) {
    match ev {
        MrpackImportProgress::InstallingGameAndLoader { mc_version } => {
            let _ = tx.try_send(InstallTaskEvent::Stage(
                DownloadTaskStage::InstallingLoader,
                Some(format!("Minecraft {mc_version}")),
            ));
        }
        MrpackImportProgress::DownloadingFiles {
            total_files,
            total_bytes,
        } => {
            let _ = tx.try_send(InstallTaskEvent::Stage(
                DownloadTaskStage::InstallingContent,
                None,
            ));
            let _ = tx.try_send(InstallTaskEvent::FilesTotal(total_files));
            let _ = tx.try_send(InstallTaskEvent::BytesTotal(total_bytes));
        }
        MrpackImportProgress::FileCompleted {
            bytes,
            deduplicated,
        } => {
            let progress = if deduplicated {
                DownloadProgressEvent::Skipped {
                    destination: PathBuf::new(),
                    bytes,
                }
            } else {
                DownloadProgressEvent::Completed {
                    destination: PathBuf::new(),
                    source_url: String::new(),
                    bytes,
                }
            };
            let _ = tx.try_send(InstallTaskEvent::DownloadProgress(progress));
        }
        MrpackImportProgress::ExtractingOverrides => {
            let _ = tx.try_send(InstallTaskEvent::Stage(
                DownloadTaskStage::InstallingContent,
                Some(extracting_label.to_owned()),
            ));
        }
    }
}

struct MrpackDownloadParams {
    client: reqwest::Client,
    mirror: Arc<dyn MirrorProvider>,
    max_concurrency: usize,
    layout: silex_core::config::StorageLayout,
    file: silex_content::modrinth::VersionFile,
    instance_name: Option<String>,
    cancel: tokio_util::sync::CancellationToken,
    tx: ThrottledSender<InstallTaskEvent>,
    extracting_label: String,
}

/// 后台下载 Modrinth `.mrpack` 临时归档并执行完整整合包导入，结束后清理临时文件。
async fn download_and_import_mrpack(
    params: MrpackDownloadParams,
) -> silex_content::Result<silex_content::modpack::MrpackImportReport> {
    let MrpackDownloadParams {
        client,
        mirror,
        max_concurrency,
        layout,
        file,
        instance_name,
        cancel,
        tx,
        extracting_label,
    } = params;
    let temp_path = layout
        .resources_blobs_dir()
        .join(".tmp")
        .join(format!("mrpack-{}.mrpack", Uuid::new_v4()));

    let mut dl_task = DownloadTask::new(NetResourceKind::CommunityCdn, file.url, &temp_path);
    if file.size > 0 {
        dl_task.expected_size = Some(file.size);
        let _ = tx.try_send(InstallTaskEvent::FilesTotal(1));
        let _ = tx.try_send(InstallTaskEvent::BytesTotal(file.size));
    }
    let _ = tx.try_send(InstallTaskEvent::Stage(
        DownloadTaskStage::InstallingContent,
        Some(file.filename),
    ));
    let sha1 = file.hashes.sha1.trim();
    if !sha1.is_empty() {
        dl_task.expected_hash = Some(ExpectedHash::sha1(sha1));
    }

    let downloader = Downloader::new(
        client.clone(),
        Arc::clone(&mirror),
        DownloaderConfig::default(),
    )
    .map_err(silex_content::ContentError::Core)?;
    let tx_dl = tx.clone();
    let dl_cb = Arc::new(move |ev: DownloadProgressEvent| {
        let _ = tx_dl.try_send(InstallTaskEvent::DownloadProgress(ev));
    });
    downloader
        .download_file(&dl_task, cancel.clone(), Some(dl_cb))
        .await
        .map_err(silex_content::ContentError::Core)?;

    let dl_cfg = DownloaderConfig {
        max_concurrency,
        ..DownloaderConfig::default()
    };
    let mgr = ResourceManager::open(layout)?;
    let opts = MrpackImportOptions {
        instance_name,
        mirror: Some(mirror),
        downloader_config: dl_cfg,
        ..MrpackImportOptions::default()
    };
    let res = import_mrpack_with_progress(&temp_path, &mgr, &client, &opts, cancel, |ev| {
        emit_mrpack_progress(&tx, ev, &extracting_label);
    })
    .await;
    let _ = tokio::fs::remove_file(&temp_path).await;
    res
}

/// 在线下载 Modrinth 整合包 `.mrpack` 并导入为新的独立实例。
pub(crate) fn install_modpack_version(
    cx: &mut App,
    title: String,
    mut version: ProjectVersion,
    instance_name: Option<String>,
) {
    let primary_idx = version
        .files
        .iter()
        .position(|f| f.primary)
        .or_else(|| (!version.files.is_empty()).then_some(0));
    let Some(idx) = primary_idx else {
        AppState::push_toast(
            cx,
            ToastKind::Error,
            t!("downloads.modpack_no_primary_file").to_string(),
        );
        return;
    };
    let file = version.files.swap_remove(idx);

    let (client, mirror, max_concurrency, layout, modrinth, downloads, versions) = {
        let app = cx.global::<AppState>();
        (
            app.http_client(),
            app.mirror_provider(),
            app.config.max_concurrent_downloads.max(1),
            app.config.storage_layout(),
            CommunityStoreGlobal::entity(cx),
            DownloadStoreGlobal::entity(cx),
            crate::features::instances::InstanceStoreGlobal::entity(cx),
        )
    };
    let normalized_name = instance_name
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty());
    let label = normalized_name.clone().unwrap_or(title);
    let started_toast = format!("{}: {label}", t!("downloads.install_started"));
    let task_id = format!("mrpack-{}", Uuid::new_v4().simple());
    let project_id = (!version.project_id.is_empty()).then_some(version.project_id);
    let version_id = Some(version.id);
    let cancel = downloads.update(cx, |s, cx| {
        s.register_content_task(
            ContentTaskSpec {
                id: task_id.clone(),
                label,
                stage: DownloadTaskStage::InstallingContent,
                project_id,
                version_id,
                stage_detail: Some(file.filename.clone()),
            },
            cx,
        )
    });
    modrinth.update(cx, |s, cx| {
        s.install.installing = true;
        s.last_error = None;
        cx.notify();
    });
    AppState::set_home_activity_index(cx, 0);
    AppState::push_toast(cx, ToastKind::Info, started_toast);

    let (tx, rx) = throttled_channel::<InstallTaskEvent>(256);
    spawn_task_event_pump(cx, downloads.clone(), task_id.clone(), rx);
    let extracting_label = t!("downloads.stage_extracting_pack").to_string();

    let Some(task) = TokioRuntime::spawn(cx, async move {
        download_and_import_mrpack(MrpackDownloadParams {
            client,
            mirror,
            max_concurrency,
            layout,
            file,
            instance_name: normalized_name,
            cancel,
            tx,
            extracting_label,
        })
        .await
    }) else {
        modrinth.update(cx, |s, cx| {
            s.install.installing = !s.install.installing_project_ids.is_empty();
            cx.notify();
        });
        downloads.update(cx, |s, cx| {
            s.fail_task(&task_id, t!("errors.runtime_unavailable").as_ref(), cx);
        });
        return;
    };

    cx.spawn(async move |cx: &mut AsyncApp| {
        let outcome = task.await;
        cx.update(|cx| {
            modrinth.update(cx, |s, cx| {
                s.install.installing = !s.install.installing_project_ids.is_empty();
                if let Ok(Err(err)) = &outcome {
                    s.last_error = Some(err.to_string());
                }
                cx.notify();
            });
            match outcome {
                Ok(Ok(report)) => {
                    downloads.update(cx, |s, cx| s.complete_task(&task_id, cx));
                    let finished_toast = format!(
                        "{}: {}",
                        t!("downloads.install_finished"),
                        report.instance.manifest.name
                    );
                    let (layout, auto_select) = {
                        let cfg = &cx.global::<AppState>().config;
                        (cfg.storage_layout(), cfg.auto_select_new_instance)
                    };
                    let select_id = auto_select.then_some(report.instance.manifest.id);
                    versions.update(cx, |s, cx| {
                        s.refresh_instances_and_select(layout, select_id, cx);
                    });
                    AppState::push_toast(cx, ToastKind::Success, finished_toast);
                }
                Ok(Err(err)) if err.is_cancelled() => {
                    downloads.update(cx, |s, cx| s.cancel_task(&task_id, cx));
                }
                Ok(Err(err)) => {
                    downloads.update(cx, |s, cx| s.fail_task(&task_id, err.to_string(), cx));
                    AppState::push_toast(cx, ToastKind::Error, err.to_string());
                }
                Err(err) => {
                    downloads.update(cx, |s, cx| s.fail_task(&task_id, err.to_string(), cx));
                }
            }
        });
    })
    .detach();
}

/// 导入本地 `.mrpack` 整合包为新独立实例（同步登记任务至下载队列与灵动状态岛）。
pub(crate) fn import_mrpack_file(
    cx: &mut App,
    mrpack_path: PathBuf,
    instance_name: Option<String>,
) {
    let (client, mirror, max_concurrency, layout, downloads, versions) = {
        let app = cx.global::<AppState>();
        (
            app.http_client(),
            app.mirror_provider(),
            app.config.max_concurrent_downloads.max(1),
            app.config.storage_layout(),
            DownloadStoreGlobal::entity(cx),
            crate::features::instances::InstanceStoreGlobal::entity(cx),
        )
    };
    let label = instance_name.clone().unwrap_or_else(|| {
        mrpack_path
            .file_stem()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| "modpack".to_owned())
    });
    let started_toast = format!("{}: {label}", t!("downloads.install_started"));
    let task_id = format!("mrpack-{}", Uuid::new_v4().simple());
    let cancel = downloads.update(cx, |s, cx| {
        s.register_content_task(
            ContentTaskSpec {
                id: task_id.clone(),
                label,
                stage: DownloadTaskStage::InstallingContent,
                project_id: None,
                version_id: None,
                stage_detail: None,
            },
            cx,
        )
    });
    AppState::set_home_activity_index(cx, 0);
    AppState::push_toast(cx, ToastKind::Info, started_toast);

    let (tx, rx) = throttled_channel::<InstallTaskEvent>(256);
    spawn_task_event_pump(cx, downloads.clone(), task_id.clone(), rx);
    let extracting_label = t!("downloads.stage_extracting_pack").to_string();

    let Some(task) = TokioRuntime::spawn(cx, async move {
        let dl_cfg = DownloaderConfig {
            max_concurrency,
            ..DownloaderConfig::default()
        };
        let mgr = ResourceManager::open(layout)?;
        let opts = MrpackImportOptions {
            instance_name,
            mirror: Some(mirror),
            downloader_config: dl_cfg,
            ..MrpackImportOptions::default()
        };
        import_mrpack_with_progress(&mrpack_path, &mgr, &client, &opts, cancel, |ev| {
            emit_mrpack_progress(&tx, ev, &extracting_label);
        })
        .await
    }) else {
        downloads.update(cx, |s, cx| {
            s.fail_task(&task_id, t!("errors.runtime_unavailable").as_ref(), cx);
        });
        return;
    };

    cx.spawn(async move |cx: &mut AsyncApp| {
        let outcome = task.await;
        cx.update(|cx| match outcome {
            Ok(Ok(report)) => {
                downloads.update(cx, |s, cx| s.complete_task(&task_id, cx));
                let finished_toast = format!(
                    "{}: {}",
                    t!("downloads.install_finished"),
                    report.instance.manifest.name
                );
                let (layout, auto_select) = {
                    let cfg = &cx.global::<AppState>().config;
                    (cfg.storage_layout(), cfg.auto_select_new_instance)
                };
                let select_id = auto_select.then_some(report.instance.manifest.id);
                versions.update(cx, |s, cx| {
                    s.refresh_instances_and_select(layout, select_id, cx);
                });
                AppState::push_toast(cx, ToastKind::Success, finished_toast);
            }
            Ok(Err(err)) if err.is_cancelled() => {
                downloads.update(cx, |s, cx| s.cancel_task(&task_id, cx));
            }
            Ok(Err(err)) => {
                downloads.update(cx, |s, cx| s.fail_task(&task_id, err.to_string(), cx));
                AppState::push_toast(cx, ToastKind::Error, err.to_string());
            }
            Err(err) => {
                downloads.update(cx, |s, cx| s.fail_task(&task_id, err.to_string(), cx));
            }
        });
    })
    .detach();
}

//! Modrinth 单个资源版本安装执行器与任务进度节流泵。

use std::path::PathBuf;

use gpui_kit::{App, AsyncApp, Entity};
use rust_i18n::t;
use silex_content::modrinth::{
    InstallTarget, ModrinthClient, ModrinthInstallOptions, ModrinthInstallProgress,
    ModrinthInstaller, ProjectVersion,
};
use silex_content::store::ResourceManager;
use silex_core::net::DownloadProgressEvent;
use uuid::Uuid;

use crate::app::downloads::{
    ContentTaskSpec, DownloadStoreGlobal, DownloadStoreState, DownloadTaskStage, InstallTaskEvent,
};
use crate::app::{AppState, ToastKind};
use crate::features::community::CommunityStoreGlobal;
use crate::features::community::core::CommunityStoreState;
use crate::features::community::core::installed::refresh_installed_snapshot;
use crate::infra::runtime::TokioRuntime;
use crate::infra::runtime::throttle::{
    DEFAULT_MAX_BATCH_SIZE, DEFAULT_THROTTLE_INTERVAL, ThrottledReceiver, ThrottledSender,
    throttled_channel,
};

/// 后台泵送节流事件至下载队列状态实体（驱动列表按钮、任务面板与主页灵动岛实时刷新）。
pub(super) fn spawn_task_event_pump(
    cx: &mut App,
    downloads: Entity<DownloadStoreState>,
    task_id: String,
    mut rx: ThrottledReceiver<InstallTaskEvent>,
) {
    cx.spawn(async move |cx: &mut AsyncApp| {
        let executor = cx.background_executor().clone();
        while let Some(batch) = rx
            .recv_batch(&executor, DEFAULT_THROTTLE_INTERVAL, DEFAULT_MAX_BATCH_SIZE)
            .await
        {
            cx.update(|cx| {
                downloads.update(cx, |s, cx| {
                    s.apply_task_events(&task_id, &batch, cx);
                });
            });
        }
    })
    .detach();
}

fn emit_modrinth_progress(
    tx: &ThrottledSender<InstallTaskEvent>,
    ev: ModrinthInstallProgress,
    resolving_deps_label: &str,
) {
    match ev {
        ModrinthInstallProgress::ResolvingDependencies => {
            let _ = tx.try_send(InstallTaskEvent::Stage(
                DownloadTaskStage::InstallingContent,
                Some(resolving_deps_label.to_owned()),
            ));
        }
        ModrinthInstallProgress::Planned {
            total_files,
            total_bytes,
        } => {
            let _ = tx.try_send(InstallTaskEvent::FilesTotal(total_files));
            let _ = tx.try_send(InstallTaskEvent::BytesTotal(total_bytes));
        }
        ModrinthInstallProgress::FileStarted { file_name, .. } => {
            let _ = tx.try_send(InstallTaskEvent::Stage(
                DownloadTaskStage::InstallingContent,
                Some(file_name),
            ));
        }
        ModrinthInstallProgress::FileProgress {
            downloaded_bytes, ..
        } => {
            let _ = tx.try_send(InstallTaskEvent::InFlightBytes(downloaded_bytes));
        }
        ModrinthInstallProgress::FileCompleted {
            file_name,
            bytes,
            deduplicated,
        } => {
            let progress = if deduplicated {
                DownloadProgressEvent::Skipped {
                    destination: PathBuf::from(file_name),
                    bytes,
                }
            } else {
                DownloadProgressEvent::Completed {
                    destination: PathBuf::from(file_name),
                    source_url: String::new(),
                    bytes,
                }
            };
            let _ = tx.try_send(InstallTaskEvent::DownloadProgress(progress));
        }
    }
}

/// 下载并安装指定 Modrinth 资源及其前置依赖（同步登记任务至下载队列与灵动状态岛）。
pub(crate) fn install_project_version(
    cx: &mut App,
    title: String,
    version: ProjectVersion,
    target: InstallTarget,
) {
    if !version.project_id.is_empty()
        && CommunityStoreGlobal::entity(cx)
            .read(cx)
            .install
            .installing_project_ids
            .contains(&version.project_id)
    {
        return;
    }
    let downloads = DownloadStoreGlobal::entity(cx);
    let project_id = (!version.project_id.is_empty()).then(|| version.project_id.clone());
    let version_id = Some(version.id.clone());
    let task_id = format!("mr-{}", Uuid::new_v4().simple());
    let cancel = downloads.update(cx, |s, cx| {
        s.register_content_task(
            ContentTaskSpec {
                id: task_id.clone(),
                label: title.clone(),
                stage: DownloadTaskStage::InstallingContent,
                project_id,
                version_id,
                stage_detail: Some(t!("downloads.stage_resolving_deps").to_string()),
            },
            cx,
        )
    });
    AppState::set_home_activity_index(cx, 0);
    AppState::push_toast(
        cx,
        ToastKind::Info,
        format!("{}: {title}", t!("downloads.install_started")),
    );
    run_install_project_version_with_task(cx, title, version, target, task_id, cancel);
}

pub(super) fn run_install_project_version_with_task(
    cx: &mut App,
    title: String,
    version: ProjectVersion,
    target: InstallTarget,
    task_id: String,
    cancel: tokio_util::sync::CancellationToken,
) {
    let (client, mirror, layout, root_file_name, modrinth, downloads) = {
        let app = cx.global::<AppState>();
        let root_file_name = version.primary_file().map(|f| {
            app.config
                .community_file_name_format
                .format_file_name(&f.filename, Some(&title))
        });
        (
            app.http_client(),
            app.mirror_provider(),
            app.config.storage_layout(),
            root_file_name,
            CommunityStoreGlobal::entity(cx),
            DownloadStoreGlobal::entity(cx),
        )
    };
    let instance_id = target.instance_id().to_owned();
    let project_id = version.project_id.clone();
    let (game_version, loader) = modrinth.update(cx, |s, cx| {
        s.install.installing = true;
        if !project_id.is_empty() {
            s.install.installing_project_ids.insert(project_id.clone());
        }
        s.last_error = None;
        cx.notify();
        let gv = s
            .search
            .game_version
            .clone()
            .or_else(|| version.game_versions.first().cloned());
        let ld = s
            .search
            .loader
            .clone()
            .or_else(|| version.loaders.first().cloned());
        (gv, ld)
    });

    let (tx, rx) = throttled_channel::<InstallTaskEvent>(256);
    spawn_task_event_pump(cx, downloads.clone(), task_id.clone(), rx);
    let resolving_deps_label = t!("downloads.stage_resolving_deps").to_string();

    let Some(task) = TokioRuntime::spawn(cx, async move {
        let mgr = ResourceManager::open(layout)?;
        let installer = ModrinthInstaller::new(
            ModrinthClient::new(client).with_mirror_provider(mirror),
            mgr,
        );
        let opts = ModrinthInstallOptions {
            game_version,
            loader,
            resolve_required_dependencies: true,
            lookup_existing_hashes_online: true,
            root_file_name,
        };
        installer
            .install_version_with_progress(&version, &target, &opts, cancel, |ev| {
                emit_modrinth_progress(&tx, ev, &resolving_deps_label);
            })
            .await
    }) else {
        modrinth.update(cx, |s, cx| {
            s.install.installing_project_ids.remove(&project_id);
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
                s.install.installing_project_ids.remove(&project_id);
                s.install.installing = !s.install.installing_project_ids.is_empty();
                if let Ok(Err(err)) = &outcome {
                    s.last_error = Some(err.to_string());
                }
                cx.notify();
            });
            match outcome {
                Ok(Ok(report)) => {
                    modrinth.update(cx, CommunityStoreState::clear_dependency_plan);
                    downloads.update(cx, |s, cx| s.complete_task(&task_id, cx));
                    crate::features::instances::resources::actions::sync_and_load_instance(
                        cx,
                        instance_id.clone(),
                    );
                    refresh_installed_snapshot(cx, instance_id);
                    let dep_count = report.dependencies.len();
                    let msg = if dep_count > 0 {
                        t!(
                            "downloads.community_install_with_deps_toast",
                            name = title,
                            count = dep_count
                        )
                        .to_string()
                    } else {
                        format!("{}: {title}", t!("downloads.install_finished"))
                    };
                    AppState::push_toast(cx, ToastKind::Success, msg);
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

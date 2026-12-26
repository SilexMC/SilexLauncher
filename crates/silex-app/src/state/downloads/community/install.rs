//! Modrinth 资源下载安装、在线 `.mrpack` 整合包安装与本地整合包导入异步动作。

use std::path::PathBuf;
use std::sync::Arc;

use gpui_kit::{App, AsyncApp};
use rust_i18n::t;
use silex_content::modpack::{MrpackImportOptions, import_mrpack};
use silex_content::modrinth::{
    InstallTarget, ModrinthClient, ModrinthInstallOptions, ModrinthInstaller, ProjectVersion,
};
use silex_content::store::ResourceManager;
use silex_core::net::{
    DefaultMirrorProvider, DownloadTask, Downloader, DownloaderConfig, ExpectedHash,
    HttpClientOptions, MirrorPolicy, MirrorProvider, ResourceKind as NetResourceKind,
    build_http_client,
};
use uuid::Uuid;

use crate::runtime::TokioRuntime;
use crate::state::downloads::DownloadTaskStage;
use crate::state::{AppState, ToastKind};

/// 下载并安装指定 Modrinth 资源及其前置依赖（同步登记任务至下载队列与灵动状态岛）。
pub(crate) fn install_project_version(
    cx: &mut App,
    title: String,
    version: ProjectVersion,
    target: InstallTarget,
) {
    let (config, modrinth, downloads) = {
        let app = cx.global::<AppState>();
        (
            app.config.clone(),
            app.community.clone(),
            app.downloads.clone(),
        )
    };
    let layout = config.storage_layout();
    let instance_id = target.instance_id().to_owned();
    let task_id = format!("mr-{}", Uuid::new_v4().simple());
    let cancel = downloads.update(cx, |s, cx| {
        s.register_content_task(
            task_id.clone(),
            title.clone(),
            DownloadTaskStage::InstallingContent,
            cx,
        )
    });
    let (game_version, loader) = modrinth.update(cx, |s, cx| {
        s.installing = true;
        s.last_error = None;
        cx.notify();
        let gv = s
            .game_version
            .clone()
            .or_else(|| version.game_versions.first().cloned());
        let ld = s
            .loader
            .clone()
            .or_else(|| version.loaders.first().cloned());
        (gv, ld)
    });

    let Some(task) = TokioRuntime::spawn(cx, async move {
        let client = build_http_client(&HttpClientOptions::from_app_config(&config))?;
        let mgr = ResourceManager::open(layout)?;
        let installer = ModrinthInstaller::new(ModrinthClient::new(client), mgr);
        let opts = ModrinthInstallOptions {
            game_version,
            loader,
            resolve_required_dependencies: true,
            lookup_existing_hashes_online: true,
        };
        installer
            .install_version(&version, &target, &opts, cancel)
            .await
    }) else {
        return;
    };

    cx.spawn(async move |cx: &mut AsyncApp| {
        let outcome = task.await;
        cx.update(|cx| {
            modrinth.update(cx, |s, cx| {
                s.installing = false;
                if let Ok(Err(err)) = &outcome {
                    s.last_error = Some(err.to_string());
                }
                cx.notify();
            });
            match outcome {
                Ok(Ok(report)) => {
                    modrinth.update(cx, |s, cx| s.clear_dependency_plan(cx));
                    downloads.update(cx, |s, cx| s.complete_task(&task_id, cx));
                    crate::state::instances::resources::actions::sync_and_load_instance(
                        cx,
                        instance_id,
                    );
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

/// 后台下载 Modrinth `.mrpack` 临时归档并执行完整整合包导入，结束后清理临时文件。
async fn download_and_import_mrpack(
    config: silex_core::config::AppConfig,
    layout: silex_core::config::StorageLayout,
    file: silex_content::modrinth::VersionFile,
    instance_name: Option<String>,
    cancel: tokio_util::sync::CancellationToken,
) -> silex_content::Result<silex_content::modpack::MrpackImportReport> {
    let client = build_http_client(&HttpClientOptions::from_app_config(&config))?;
    let temp_path = layout
        .resources_blobs_dir()
        .join(".tmp")
        .join(format!("mrpack-{}.mrpack", Uuid::new_v4()));

    let mut dl_task = DownloadTask::new(NetResourceKind::ClientData, file.url.clone(), &temp_path);
    if file.size > 0 {
        dl_task.expected_size = Some(file.size);
    }
    let sha1 = file.hashes.sha1.trim();
    if !sha1.is_empty() {
        dl_task.expected_hash = Some(ExpectedHash::sha1(sha1));
    }

    let official_mirror: Arc<dyn MirrorProvider> =
        Arc::new(DefaultMirrorProvider::new(MirrorPolicy::OfficialOnly));
    let downloader = Downloader::new(client.clone(), official_mirror, DownloaderConfig::default())
        .map_err(silex_content::ContentError::Core)?;
    downloader
        .download_file(&dl_task, cancel.clone(), None)
        .await
        .map_err(silex_content::ContentError::Core)?;

    let mirror: Arc<dyn MirrorProvider> = Arc::new(DefaultMirrorProvider::new(config.mirror));
    let dl_cfg = DownloaderConfig {
        max_concurrency: config.max_concurrent_downloads.max(1),
        ..DownloaderConfig::default()
    };
    let mgr = ResourceManager::open(layout)?;
    let opts = MrpackImportOptions {
        instance_name,
        mirror: Some(mirror),
        downloader_config: dl_cfg,
        ..MrpackImportOptions::default()
    };
    let res = import_mrpack(&temp_path, &mgr, &client, &opts, cancel).await;
    let _ = tokio::fs::remove_file(&temp_path).await;
    res
}

/// 在线下载 Modrinth 整合包 `.mrpack` 并导入为新的独立实例。
pub(crate) fn install_modpack_version(
    cx: &mut App,
    title: String,
    version: ProjectVersion,
    instance_name: Option<String>,
) {
    let Some(file) = version.primary_file().cloned() else {
        AppState::push_toast(
            cx,
            ToastKind::Error,
            t!("downloads.modpack_no_primary_file").to_string(),
        );
        return;
    };

    let (config, modrinth, downloads, versions) = {
        let app = cx.global::<AppState>();
        (
            app.config.clone(),
            app.community.clone(),
            app.downloads.clone(),
            app.instances.clone(),
        )
    };
    let normalized_name = instance_name
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty());
    let label = normalized_name.clone().unwrap_or(title);
    let task_id = format!("mrpack-{}", Uuid::new_v4().simple());
    let cancel = downloads.update(cx, |s, cx| {
        s.register_content_task(
            task_id.clone(),
            label.clone(),
            DownloadTaskStage::InstallingContent,
            cx,
        )
    });
    modrinth.update(cx, |s, cx| {
        s.installing = true;
        s.last_error = None;
        cx.notify();
    });

    let layout = config.storage_layout();
    let layout_for_bg = layout.clone();
    let Some(task) = TokioRuntime::spawn(cx, async move {
        download_and_import_mrpack(config, layout_for_bg, file, normalized_name, cancel).await
    }) else {
        return;
    };

    cx.spawn(async move |cx: &mut AsyncApp| {
        let outcome = task.await;
        cx.update(|cx| {
            modrinth.update(cx, |s, cx| {
                s.installing = false;
                if let Ok(Err(err)) = &outcome {
                    s.last_error = Some(err.to_string());
                }
                cx.notify();
            });
            match outcome {
                Ok(Ok(report)) => {
                    downloads.update(cx, |s, cx| s.complete_task(&task_id, cx));
                    versions.update(cx, |s, cx| s.refresh_instances(layout, cx));
                    AppState::push_toast(
                        cx,
                        ToastKind::Success,
                        format!(
                            "{}: {}",
                            t!("downloads.install_finished"),
                            report.instance.manifest.name
                        ),
                    );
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
    let (config, downloads, versions) = {
        let app = cx.global::<AppState>();
        (
            app.config.clone(),
            app.downloads.clone(),
            app.instances.clone(),
        )
    };
    let layout = config.storage_layout();
    let label = instance_name.clone().unwrap_or_else(|| {
        mrpack_path
            .file_stem()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| "modpack".to_owned())
    });
    let task_id = format!("mrpack-{}", Uuid::new_v4().simple());
    let cancel = downloads.update(cx, |s, cx| {
        s.register_content_task(
            task_id.clone(),
            label.clone(),
            DownloadTaskStage::InstallingContent,
            cx,
        )
    });
    let layout_for_bg = layout.clone();

    let Some(task) = TokioRuntime::spawn(cx, async move {
        let client = build_http_client(&HttpClientOptions::from_app_config(&config))?;
        let mirror: Arc<dyn MirrorProvider> = Arc::new(DefaultMirrorProvider::new(config.mirror));
        let dl_cfg = DownloaderConfig {
            max_concurrency: config.max_concurrent_downloads.max(1),
            ..DownloaderConfig::default()
        };
        let mgr = ResourceManager::open(layout_for_bg)?;
        let opts = MrpackImportOptions {
            instance_name,
            mirror: Some(mirror),
            downloader_config: dl_cfg,
            ..MrpackImportOptions::default()
        };
        import_mrpack(&mrpack_path, &mgr, &client, &opts, cancel).await
    }) else {
        return;
    };

    cx.spawn(async move |cx: &mut AsyncApp| {
        let outcome = task.await;
        cx.update(|cx| match outcome {
            Ok(Ok(report)) => {
                downloads.update(cx, |s, cx| s.complete_task(&task_id, cx));
                versions.update(cx, |s, cx| s.refresh_instances(layout, cx));
                AppState::push_toast(
                    cx,
                    ToastKind::Success,
                    format!(
                        "{}: {}",
                        t!("downloads.install_finished"),
                        report.instance.manifest.name
                    ),
                );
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

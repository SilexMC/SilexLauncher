//! Modrinth 资源下载安装、在线 `.mrpack` 整合包安装与本地整合包导入异步动作。

use std::path::PathBuf;
use std::sync::Arc;

use gpui_kit::{App, AsyncApp};
use rust_i18n::t;
use silex_content::modpack::{
    MrpackImportOptions, MrpackImportProgress, import_mrpack_with_progress,
};
use silex_content::modrinth::{
    InstallTarget, ListVersionsQuery, ModrinthClient, ModrinthInstallOptions,
    ModrinthInstallProgress, ModrinthInstaller, ProjectType, ProjectVersion, VersionType,
};
use silex_content::store::ResourceManager;
use silex_core::net::{
    DefaultMirrorProvider, DownloadProgressEvent, DownloadTask, Downloader, DownloaderConfig,
    ExpectedHash, HttpClientOptions, MirrorProvider, ResourceKind as NetResourceKind,
    build_http_client,
};
use uuid::Uuid;

use crate::runtime::TokioRuntime;
use crate::runtime::throttle::{
    DEFAULT_MAX_BATCH_SIZE, DEFAULT_THROTTLE_INTERVAL, ThrottledSender, throttled_channel,
};
use crate::state::downloads::community::actions::cache::{
    VERSIONS_CACHE_CATEGORY, VERSIONS_SOFT_TTL, cache_get_json, cache_put_json, versions_cache_key,
};
use crate::state::downloads::community::installed::refresh_installed_snapshot;
use crate::state::downloads::community::target::{instance_loader_slug, resolve_install_target};
use crate::state::downloads::{
    ContentTaskSpec, DownloadStoreState, DownloadTaskStage, InstallTaskEvent,
};
use crate::state::{AppState, ToastKind};

/// 后台泵送节流事件至下载队列状态实体（驱动列表按钮、任务面板与主页灵动岛实时刷新）。
fn spawn_task_event_pump(
    cx: &mut App,
    downloads: gpui_kit::Entity<DownloadStoreState>,
    task_id: String,
    mut rx: crate::runtime::throttle::ThrottledReceiver<InstallTaskEvent>,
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

/// 根据目标实例的游戏版本与加载器，从项目版本列表中挑选最优兼容版本。
///
/// 优先级：通道 `Release > Beta > Alpha > Unknown`，同通道按 `date_published` 降序（最新优先）。
pub(crate) fn pick_best_compatible_version<'a>(
    versions: &'a [ProjectVersion],
    project_type: ProjectType,
    target_mc: &str,
    target_loader: Option<&str>,
) -> Option<&'a ProjectVersion> {
    let mc = target_mc.trim();
    if mc.is_empty() {
        return None;
    }
    let require_loader = matches!(project_type, ProjectType::Mod | ProjectType::Modpack);
    let loader_norm = target_loader
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_ascii_lowercase);

    let mut candidates: Vec<&ProjectVersion> = versions
        .iter()
        .filter(|v| {
            let mc_ok = v
                .game_versions
                .iter()
                .any(|gv| gv.trim().eq_ignore_ascii_case(mc));
            if !mc_ok {
                return false;
            }
            if require_loader && let Some(ref want) = loader_norm {
                v.loaders
                    .iter()
                    .any(|ld| ld.trim().eq_ignore_ascii_case(want))
            } else {
                true
            }
        })
        .collect();

    candidates.sort_by(|a, b| {
        let rank = |vt: VersionType| match vt {
            VersionType::Release => 0u8,
            VersionType::Beta => 1u8,
            VersionType::Alpha => 2u8,
            VersionType::Unknown => 3u8,
        };
        rank(a.version_type)
            .cmp(&rank(b.version_type))
            .then_with(|| b.date_published.cmp(&a.date_published))
    });

    candidates.into_iter().next()
}

/// 列表页一键安装：立即登记下载任务与提示，按当前选定目标实例解析兼容版本并连同前置依赖一并安装。
pub(crate) fn quick_install_project(
    cx: &mut App,
    project_id: String,
    title: String,
    project_type: ProjectType,
) {
    let Some(target) = resolve_install_target(project_type, cx) else {
        return;
    };
    let instance_id = target.instance_id().to_owned();
    let (
        target_mc,
        target_loader,
        already_installing,
        http_client,
        mirror,
        remote_cache,
        modrinth,
        downloads,
    ) = {
        let app = cx.global::<AppState>();
        let ver = app.instances.read(cx);
        let inst = ver
            .instances
            .iter()
            .find(|i| i.manifest.id == instance_id)
            .or_else(|| ver.active_instance());
        let (mc, loader) = match inst {
            Some(i) => (
                i.manifest.mc_version.clone(),
                instance_loader_slug(i.manifest.loader.kind).map(str::to_owned),
            ),
            None => (String::new(), None),
        };
        let busy = app
            .community
            .read(cx)
            .installing_project_ids
            .contains(&project_id);
        (
            mc,
            loader,
            busy,
            app.http_client(),
            app.mirror_provider(),
            app.remote_cache(),
            app.community.clone(),
            app.downloads.clone(),
        )
    };

    if already_installing {
        return;
    }

    let task_id = format!("mr-{}", Uuid::new_v4().simple());
    let cancel = downloads.update(cx, |s, cx| {
        s.register_content_task(
            ContentTaskSpec {
                id: task_id.clone(),
                label: title.clone(),
                stage: DownloadTaskStage::InstallingContent,
                project_id: Some(project_id.clone()),
                version_id: None,
                stage_detail: Some(t!("downloads.stage_resolving_version").to_string()),
            },
            cx,
        )
    });
    modrinth.update(cx, |s, cx| {
        s.installing = true;
        s.installing_project_ids.insert(project_id.clone());
        s.last_error = None;
        cx.notify();
    });
    AppState::set_home_activity_index(cx, 0);
    AppState::push_toast(
        cx,
        ToastKind::Info,
        format!("{}: {title}", t!("downloads.install_started")),
    );

    let vers_key = versions_cache_key(&project_id);
    let cached_fresh =
        match cache_get_json::<Vec<ProjectVersion>>(&remote_cache, &vers_key, VERSIONS_SOFT_TTL) {
            silex_content::cache::CacheLookup::Fresh(v) => Some(v),
            _ => None,
        };

    let pid_bg = project_id.clone();
    let cancel_for_list = cancel.clone();
    let Some(task) = TokioRuntime::spawn(cx, async move {
        if let Some(versions) = cached_fresh {
            return Ok::<_, silex_content::ContentError>(versions);
        }
        let api = ModrinthClient::new(http_client).with_mirror_provider(mirror);
        let fetched = api
            .list_project_versions(&pid_bg, &ListVersionsQuery::default(), cancel_for_list)
            .await?;
        cache_put_json(&remote_cache, &vers_key, VERSIONS_CACHE_CATEGORY, &fetched);
        Ok(fetched)
    }) else {
        modrinth.update(cx, |s, cx| {
            s.installing_project_ids.remove(&project_id);
            s.installing = !s.installing_project_ids.is_empty();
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
            let versions = match outcome {
                Ok(Ok(v)) => v,
                Ok(Err(err)) if err.is_cancelled() => {
                    modrinth.update(cx, |s, cx| {
                        s.installing_project_ids.remove(&project_id);
                        s.installing = !s.installing_project_ids.is_empty();
                        cx.notify();
                    });
                    downloads.update(cx, |s, cx| s.cancel_task(&task_id, cx));
                    return;
                }
                Ok(Err(err)) => {
                    modrinth.update(cx, |s, cx| {
                        s.installing_project_ids.remove(&project_id);
                        s.installing = !s.installing_project_ids.is_empty();
                        cx.notify();
                    });
                    downloads.update(cx, |s, cx| s.fail_task(&task_id, err.to_string(), cx));
                    AppState::push_toast(cx, ToastKind::Error, err.to_string());
                    return;
                }
                Err(err) => {
                    modrinth.update(cx, |s, cx| {
                        s.installing_project_ids.remove(&project_id);
                        s.installing = !s.installing_project_ids.is_empty();
                        cx.notify();
                    });
                    downloads.update(cx, |s, cx| s.fail_task(&task_id, err.to_string(), cx));
                    AppState::push_toast(cx, ToastKind::Error, err.to_string());
                    return;
                }
            };

            let best = pick_best_compatible_version(
                &versions,
                project_type,
                &target_mc,
                target_loader.as_deref(),
            )
            .cloned();

            let Some(chosen) = best else {
                let msg = t!(
                    "downloads.quick_install_no_compatible",
                    name = title,
                    mc = target_mc
                )
                .to_string();
                modrinth.update(cx, |s, cx| {
                    s.installing_project_ids.remove(&project_id);
                    s.installing = !s.installing_project_ids.is_empty();
                    cx.notify();
                });
                downloads.update(cx, |s, cx| s.fail_task(&task_id, msg.clone(), cx));
                AppState::push_toast(cx, ToastKind::Warning, msg);
                return;
            };

            downloads.update(cx, |s, cx| {
                s.set_task_community_version(
                    &task_id,
                    Some(chosen.id.clone()),
                    Some(t!("downloads.stage_resolving_deps").to_string()),
                    cx,
                );
            });
            run_install_project_version_with_task(cx, title, chosen, target, task_id, cancel);
        });
    })
    .detach();
}

/// 下载并安装指定 Modrinth 资源及其前置依赖（同步登记任务至下载队列与灵动状态岛）。
pub(crate) fn install_project_version(
    cx: &mut App,
    title: String,
    version: ProjectVersion,
    target: InstallTarget,
) {
    let downloads = cx.global::<AppState>().downloads.clone();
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

fn run_install_project_version_with_task(
    cx: &mut App,
    title: String,
    version: ProjectVersion,
    target: InstallTarget,
    task_id: String,
    cancel: tokio_util::sync::CancellationToken,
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
    let project_id = version.project_id.clone();
    let (game_version, loader) = modrinth.update(cx, |s, cx| {
        s.installing = true;
        if !project_id.is_empty() {
            s.installing_project_ids.insert(project_id.clone());
        }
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

    let root_file_name = version.primary_file().map(|f| {
        config
            .community_file_name_format
            .format_file_name(&f.filename, Some(&title))
    });

    let (tx, rx) = throttled_channel::<InstallTaskEvent>(256);
    spawn_task_event_pump(cx, downloads.clone(), task_id.clone(), rx);
    let resolving_deps_label = t!("downloads.stage_resolving_deps").to_string();

    let Some(task) = TokioRuntime::spawn(cx, async move {
        let client = build_http_client(&HttpClientOptions::from_app_config(&config))?;
        let mirror: Arc<dyn MirrorProvider> =
            Arc::new(DefaultMirrorProvider::from_app_config(&config));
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
            s.installing_project_ids.remove(&project_id);
            s.installing = !s.installing_project_ids.is_empty();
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
                s.installing_project_ids.remove(&project_id);
                s.installing = !s.installing_project_ids.is_empty();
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

/// 后台下载 Modrinth `.mrpack` 临时归档并执行完整整合包导入，结束后清理临时文件。
async fn download_and_import_mrpack(
    config: silex_core::config::AppConfig,
    layout: silex_core::config::StorageLayout,
    file: silex_content::modrinth::VersionFile,
    instance_name: Option<String>,
    cancel: tokio_util::sync::CancellationToken,
    tx: ThrottledSender<InstallTaskEvent>,
    extracting_label: String,
) -> silex_content::Result<silex_content::modpack::MrpackImportReport> {
    let client = build_http_client(&HttpClientOptions::from_app_config(&config))?;
    let temp_path = layout
        .resources_blobs_dir()
        .join(".tmp")
        .join(format!("mrpack-{}.mrpack", Uuid::new_v4()));

    let mut dl_task =
        DownloadTask::new(NetResourceKind::CommunityCdn, file.url.clone(), &temp_path);
    if file.size > 0 {
        dl_task.expected_size = Some(file.size);
        let _ = tx.try_send(InstallTaskEvent::FilesTotal(1));
        let _ = tx.try_send(InstallTaskEvent::BytesTotal(file.size));
    }
    let _ = tx.try_send(InstallTaskEvent::Stage(
        DownloadTaskStage::InstallingContent,
        Some(file.filename.clone()),
    ));
    let sha1 = file.hashes.sha1.trim();
    if !sha1.is_empty() {
        dl_task.expected_hash = Some(ExpectedHash::sha1(sha1));
    }

    let mirror: Arc<dyn MirrorProvider> = Arc::new(DefaultMirrorProvider::from_app_config(&config));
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
    let project_id = (!version.project_id.is_empty()).then(|| version.project_id.clone());
    let version_id = Some(version.id.clone());
    let cancel = downloads.update(cx, |s, cx| {
        s.register_content_task(
            ContentTaskSpec {
                id: task_id.clone(),
                label: label.clone(),
                stage: DownloadTaskStage::InstallingContent,
                project_id,
                version_id,
                stage_detail: Some(file.filename.clone()),
            },
            cx,
        )
    });
    modrinth.update(cx, |s, cx| {
        s.installing = true;
        s.last_error = None;
        cx.notify();
    });
    AppState::set_home_activity_index(cx, 0);
    AppState::push_toast(
        cx,
        ToastKind::Info,
        format!("{}: {label}", t!("downloads.install_started")),
    );

    let (tx, rx) = throttled_channel::<InstallTaskEvent>(256);
    spawn_task_event_pump(cx, downloads.clone(), task_id.clone(), rx);
    let extracting_label = t!("downloads.stage_extracting_pack").to_string();

    let layout = config.storage_layout();
    let layout_for_bg = layout.clone();
    let Some(task) = TokioRuntime::spawn(cx, async move {
        download_and_import_mrpack(
            config,
            layout_for_bg,
            file,
            normalized_name,
            cancel,
            tx,
            extracting_label,
        )
        .await
    }) else {
        modrinth.update(cx, |s, cx| {
            s.installing = !s.installing_project_ids.is_empty();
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
                s.installing = !s.installing_project_ids.is_empty();
                if let Ok(Err(err)) = &outcome {
                    s.last_error = Some(err.to_string());
                }
                cx.notify();
            });
            match outcome {
                Ok(Ok(report)) => {
                    downloads.update(cx, |s, cx| s.complete_task(&task_id, cx));
                    let select_id = cx
                        .global::<AppState>()
                        .config
                        .auto_select_new_instance
                        .then(|| report.instance.manifest.id.clone());
                    versions.update(cx, |s, cx| {
                        s.refresh_instances_and_select(layout, select_id, cx);
                    });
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
            ContentTaskSpec {
                id: task_id.clone(),
                label: label.clone(),
                stage: DownloadTaskStage::InstallingContent,
                project_id: None,
                version_id: None,
                stage_detail: None,
            },
            cx,
        )
    });
    AppState::set_home_activity_index(cx, 0);
    AppState::push_toast(
        cx,
        ToastKind::Info,
        format!("{}: {label}", t!("downloads.install_started")),
    );

    let (tx, rx) = throttled_channel::<InstallTaskEvent>(256);
    spawn_task_event_pump(cx, downloads.clone(), task_id.clone(), rx);
    let extracting_label = t!("downloads.stage_extracting_pack").to_string();
    let layout_for_bg = layout.clone();

    let Some(task) = TokioRuntime::spawn(cx, async move {
        let client = build_http_client(&HttpClientOptions::from_app_config(&config))?;
        let mirror: Arc<dyn MirrorProvider> =
            Arc::new(DefaultMirrorProvider::from_app_config(&config));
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
                let select_id = cx
                    .global::<AppState>()
                    .config
                    .auto_select_new_instance
                    .then(|| report.instance.manifest.id.clone());
                versions.update(cx, |s, cx| {
                    s.refresh_instances_and_select(layout, select_id, cx);
                });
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

#[cfg(test)]
mod tests {
    use silex_content::modrinth::{ProjectType, ProjectVersion, VersionType};

    use super::pick_best_compatible_version;

    fn make_ver(
        id: &str,
        vt: VersionType,
        mc: &[&str],
        loaders: &[&str],
        date: &str,
    ) -> ProjectVersion {
        ProjectVersion {
            id: id.to_owned(),
            project_id: "p1".to_owned(),
            name: id.to_owned(),
            version_number: "1.0".to_owned(),
            changelog: None,
            version_type: vt,
            loaders: loaders.iter().map(|s| (*s).to_owned()).collect(),
            game_versions: mc.iter().map(|s| (*s).to_owned()).collect(),
            featured: false,
            downloads: 0,
            date_published: Some(date.to_owned()),
            files: Vec::new(),
            dependencies: Vec::new(),
        }
    }

    #[test]
    fn picks_newest_release_matching_mc_and_loader() {
        let versions = vec![
            make_ver(
                "alpha-new",
                VersionType::Alpha,
                &["1.21.1"],
                &["fabric"],
                "2026-05-01T00:00:00Z",
            ),
            make_ver(
                "rel-old",
                VersionType::Release,
                &["1.21.1"],
                &["fabric"],
                "2026-03-01T00:00:00Z",
            ),
            make_ver(
                "rel-new",
                VersionType::Release,
                &["1.21.1"],
                &["fabric"],
                "2026-04-01T00:00:00Z",
            ),
            make_ver(
                "rel-forge",
                VersionType::Release,
                &["1.21.1"],
                &["forge"],
                "2026-06-01T00:00:00Z",
            ),
        ];

        let picked =
            pick_best_compatible_version(&versions, ProjectType::Mod, "1.21.1", Some("fabric"));
        assert_eq!(picked.map(|v| v.id.as_str()), Some("rel-new"));
    }

    #[test]
    fn ignores_loader_for_resource_packs_and_shaders() {
        let versions = vec![make_ver(
            "rp-1",
            VersionType::Release,
            &["1.21.1"],
            &["minecraft"],
            "2026-04-01T00:00:00Z",
        )];

        let picked = pick_best_compatible_version(
            &versions,
            ProjectType::ResourcePack,
            "1.21.1",
            Some("fabric"),
        );
        assert_eq!(picked.map(|v| v.id.as_str()), Some("rp-1"));
    }
}

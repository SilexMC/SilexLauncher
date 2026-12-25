//! Modrinth 搜索、详情、前置依赖预检、资源安装与 `.mrpack` 导入异步动作。

use std::path::PathBuf;
use std::sync::Arc;

use gpui_kit::{App, AsyncApp};
use rust_i18n::t;
use silex_content::modpack::{MrpackImportOptions, import_mrpack};
use silex_content::modrinth::{
    InstallTarget, ListVersionsQuery, ModrinthClient, ModrinthInstallOptions, ModrinthInstaller,
    ProjectVersion,
};
use silex_content::store::ResourceManager;
use silex_core::net::{
    DefaultMirrorProvider, DownloaderConfig, HttpClientOptions, MirrorProvider, build_http_client,
};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use crate::runtime::TokioRuntime;
use crate::state::downloads::DownloadTaskStage;
use crate::state::{AppState, ToastKind};

/// 异步搜索 Modrinth 社区资源（自动取消前次在途搜索）。
#[allow(dead_code)]
pub(crate) fn search_projects(cx: &mut App, reset_offset: bool) {
    let (config, modrinth) = {
        let app = cx.global::<AppState>();
        (app.config.clone(), app.modrinth.clone())
    };
    let cancel = CancellationToken::new();
    let query = modrinth.update(cx, |s, cx| {
        if let Some(prev) = s.search_cancel.take() {
            prev.cancel();
        }
        if reset_offset {
            s.offset = 0;
        }
        s.search_cancel = Some(cancel.clone());
        s.searching = true;
        s.last_error = None;
        cx.notify();
        s.build_search_query()
    });

    let Some(task) = TokioRuntime::spawn(cx, async move {
        let client = build_http_client(&HttpClientOptions::from_app_config(&config))?;
        ModrinthClient::new(client).search(&query, cancel).await
    }) else {
        return;
    };

    cx.spawn(async move |cx: &mut AsyncApp| {
        let outcome = task.await;
        cx.update(|cx| {
            modrinth.update(cx, |s, cx| {
                s.searching = false;
                s.search_cancel = None;
                match outcome {
                    Ok(Ok(res)) => {
                        s.total_hits = res.total_hits;
                        s.offset = res.offset;
                        s.hits = res.hits;
                    }
                    Ok(Err(err)) if err.is_cancelled() => {}
                    Ok(Err(err)) => s.last_error = Some(err.to_string()),
                    Err(err) => s.last_error = Some(err.to_string()),
                }
                cx.notify();
            });
        });
    })
    .detach();
}

/// 打开指定项目的详情与版本列表。
#[allow(dead_code)]
pub(crate) fn open_project_detail(cx: &mut App, project_id: String) {
    let (config, modrinth) = {
        let app = cx.global::<AppState>();
        (app.config.clone(), app.modrinth.clone())
    };
    let (game_version, loader) = modrinth.update(cx, |s, cx| {
        s.detail_loading = true;
        s.dependency_plan = None;
        s.last_error = None;
        cx.notify();
        (s.game_version.clone(), s.loader.clone())
    });

    let Some(task) = TokioRuntime::spawn(cx, async move {
        let client = build_http_client(&HttpClientOptions::from_app_config(&config))?;
        let api = ModrinthClient::new(client);
        let detail = api
            .get_project(&project_id, CancellationToken::new())
            .await?;
        let ver_query = ListVersionsQuery {
            loaders: loader.into_iter().collect(),
            game_versions: game_version.into_iter().collect(),
            featured: None,
        };
        let versions = api
            .list_project_versions(&project_id, &ver_query, CancellationToken::new())
            .await?;
        Ok::<_, silex_content::ContentError>((detail, versions))
    }) else {
        return;
    };

    cx.spawn(async move |cx: &mut AsyncApp| {
        let outcome = task.await;
        cx.update(|cx| {
            modrinth.update(cx, |s, cx| {
                s.detail_loading = false;
                match outcome {
                    Ok(Ok((detail, versions))) => {
                        s.selected_project = Some(detail);
                        s.selected_versions = versions;
                    }
                    Ok(Err(err)) => s.last_error = Some(err.to_string()),
                    Err(err) => s.last_error = Some(err.to_string()),
                }
                cx.notify();
            });
        });
    })
    .detach();
}

/// 预解析指定 Modrinth 版本所需的 `required` 前置依赖。
#[allow(dead_code)]
pub(crate) fn plan_version_dependencies(
    cx: &mut App,
    version: ProjectVersion,
    target: InstallTarget,
) {
    let (config, modrinth) = {
        let app = cx.global::<AppState>();
        (app.config.clone(), app.modrinth.clone())
    };
    let layout = config.storage_layout();
    let (game_version, loader) = modrinth.update(cx, |s, cx| {
        s.planning_deps = true;
        s.dependency_plan = None;
        s.last_error = None;
        cx.notify();
        (s.game_version.clone(), s.loader.clone())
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
            .plan_dependencies(&version, &target, &opts, CancellationToken::new())
            .await
    }) else {
        return;
    };

    cx.spawn(async move |cx: &mut AsyncApp| {
        let outcome = task.await;
        cx.update(|cx| {
            modrinth.update(cx, |s, cx| {
                s.planning_deps = false;
                match outcome {
                    Ok(Ok(plan)) => s.dependency_plan = Some(plan),
                    Ok(Err(err)) => s.last_error = Some(err.to_string()),
                    Err(err) => s.last_error = Some(err.to_string()),
                }
                cx.notify();
            });
        });
    })
    .detach();
}

/// 下载并安装指定 Modrinth 资源及其前置依赖（同步登记任务至下载队列与灵动状态岛）。
#[allow(dead_code)]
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
            app.modrinth.clone(),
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
        (s.game_version.clone(), s.loader.clone())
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
                Ok(Ok(_report)) => {
                    downloads.update(cx, |s, cx| s.complete_task(&task_id, cx));
                    crate::state::resources::actions::sync_and_load_instance(cx, instance_id);
                    AppState::push_toast(
                        cx,
                        ToastKind::Success,
                        format!("{}: {title}", t!("downloads.install_finished")),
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
#[allow(dead_code)]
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
            app.versions.clone(),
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

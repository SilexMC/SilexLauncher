//! 联合安装后台执行管线（原版 -> 主 Loader -> Processor -> OptiFine 与自动纳管）。

use std::path::{Path, PathBuf};
use std::sync::Arc;

use silex_content::ContentError;
use silex_content::modrinth::{
    InstallTarget, ListVersionsQuery, ModrinthClient, ModrinthInstallOptions, ModrinthInstaller,
    VersionType,
};
use silex_content::store::{ImportExternalRequest, ResourceKind, ResourceManager};
use silex_core::CoreError;
use silex_core::config::{AppConfig, LauncherPaths, StorageLayout};
use silex_core::instance::LoaderKind;
use silex_core::java::{detect_all_javas, select_java_for_version};
use silex_core::loader::{
    FabricInstallEvent, FabricInstallOptions, ForgeInstallEvent, ForgeInstallOptions,
    InstanceBinding, LoaderService, NeoForgeInstallEvent, NeoForgeInstallOptions,
    OptiFineInstallEvent, OptiFineInstallMode, OptiFineInstallOptions,
};
use silex_core::minecraft::{
    InstallEvent, InstallOptions, RuleContext, VanillaInstaller, resolve_version_metadata,
};
use silex_core::net::{
    DefaultMirrorProvider, DownloaderConfig, HttpClientOptions, MirrorProvider, build_http_client,
};
use tokio_util::sync::CancellationToken;

use crate::app::downloads::task::DownloadTaskStage;
use crate::features::downloads::loader::{
    InstallTaskEvent, LoaderInstallSelection, loader_display_name,
};
use crate::infra::runtime::throttle::ThrottledSender;

/// 外部游戏目录全量迁入与运行环境补全请求参数。
pub(super) struct ExternalDirImportRequest {
    pub(super) config: AppConfig,
    pub(super) paths: Option<LauncherPaths>,
    pub(super) layout: StorageLayout,
    pub(super) request: ImportExternalRequest,
}

/// 外部游戏目录全量迁入与运行环境补全的执行结果。
pub(super) struct ExternalDirImportOutcome {
    pub(super) instance_id: String,
    pub(super) instance_name: String,
    pub(super) resources_count: usize,
    pub(super) exclusive_files: usize,
}

/// 迁入外部游戏目录并自动补全缺失的原版 Minecraft 与 Mod Loader 运行环境。
pub(super) async fn execute_external_dir_import(
    req: ExternalDirImportRequest,
    cancel: CancellationToken,
    tx: ThrottledSender<InstallTaskEvent>,
) -> silex_core::Result<ExternalDirImportOutcome> {
    let ExternalDirImportRequest {
        config,
        paths,
        layout,
        request,
    } = req;
    if cancel.is_cancelled() {
        return Err(CoreError::Cancelled);
    }

    let _ = tx.try_send(InstallTaskEvent::Stage(
        DownloadTaskStage::InstallingContent,
        Some(request.name.clone()),
    ));

    let layout_for_import = layout.clone();
    let report = tokio::task::spawn_blocking(move || {
        let mgr = ResourceManager::open(layout_for_import)?;
        mgr.import_external_instance(request)
    })
    .await
    .map_err(|err| CoreError::InvalidConfig {
        detail: err.to_string(),
    })?
    .map_err(content_error_to_core)?;

    let instance_id = report.instance.manifest.id.clone();
    let instance_name = report.instance.manifest.name.clone();
    let instance_dir = report.instance.instance_dir.clone();
    let mc_version = report.instance.manifest.mc_version.clone();
    let loader = report.instance.manifest.loader.clone();
    let resources_count = report.ingested_new.saturating_add(report.deduplicated);
    let exclusive_files = report.copied_exclusive_files;

    let runtime_result = async {
        if cancel.is_cancelled() {
            return Err(CoreError::Cancelled);
        }

        let client = build_http_client(&HttpClientOptions::from_app_config(&config))?;
        let mirror: Arc<dyn MirrorProvider> =
            Arc::new(DefaultMirrorProvider::from_app_config(&config));
        let dl_cfg = DownloaderConfig {
            max_concurrency: config.max_concurrent_downloads.max(1),
            ..DownloaderConfig::default()
        };

        let vanilla = VanillaInstaller::new(client.clone(), Arc::clone(&mirror), dl_cfg.clone())?;
        let mut vanilla_opts = InstallOptions::for_storage(layout.clone());
        vanilla_opts.auto_init_instance = false;
        if let Some(p) = paths {
            vanilla_opts =
                vanilla_opts.with_manifest_cache_path(p.cache_dir.join("version_manifest_v2.json"));
        }
        let tx_vanilla = tx.clone();
        let vanilla_cb = Arc::new(move |event: InstallEvent| {
            let _ = tx_vanilla.try_send(InstallTaskEvent::Vanilla(event));
        });
        vanilla
            .install_version(&mc_version, &vanilla_opts, cancel.clone(), Some(vanilla_cb))
            .await?;

        if loader.kind != LoaderKind::Vanilla
            && let Some(loader_ver) = loader
                .version
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
        {
            let service = LoaderService::new(client, mirror, dl_cfg)?;
            let exec_ctx = LoaderExecContext {
                service: &service,
                layout: &layout,
                mc_version: &mc_version,
                cancel: &cancel,
                tx: &tx,
            };
            let detail = format!("{} {loader_ver}", loader_display_name(loader.kind));
            let _ = tx.try_send(InstallTaskEvent::Stage(
                DownloadTaskStage::InstallingLoader,
                Some(detail),
            ));
            let binding = InstanceBinding::new(layout.clone(), instance_id.clone());

            if loader.kind == LoaderKind::OptiFine {
                let mods_dir = instance_dir.join("mods");
                install_optifine(
                    &exec_ctx,
                    OptiFineInstallTarget {
                        optifine_version: loader_ver,
                        is_forge_coexist: false,
                        mods_dir: &mods_dir,
                        instance_id: &instance_id,
                        binding: Some(binding),
                    },
                )
                .await?;
            } else {
                install_primary_loader(&exec_ctx, loader.kind, loader_ver, binding).await?;
            }
        }

        Ok::<(), CoreError>(())
    }
    .await;

    if let Err(err) = runtime_result {
        let cleanup_layout = layout.clone();
        let cleanup_id = instance_id.clone();
        drop(
            tokio::task::spawn_blocking(move || {
                if let Ok(mgr) = ResourceManager::open(cleanup_layout)
                    && let Err(cleanup_err) = mgr.remove_instance(&cleanup_id)
                {
                    tracing::warn!(
                        instance_id = %cleanup_id,
                        error = %cleanup_err,
                        "外部目录导入运行环境补全失败后清理半成品实例失败"
                    );
                }
            })
            .await,
        );
        return Err(err);
    }

    let _ = tx.try_send(InstallTaskEvent::Completed);
    Ok(ExternalDirImportOutcome {
        instance_id,
        instance_name,
        resources_count,
        exclusive_files,
    })
}

fn content_error_to_core(err: ContentError) -> CoreError {
    match err {
        ContentError::Core(core_err) => core_err,
        other => CoreError::InvalidConfig {
            detail: other.to_string(),
        },
    }
}

/// 联合安装任务的完整请求参数。
pub(super) struct CombinedInstallRequest {
    pub(super) config: AppConfig,
    pub(super) paths: Option<LauncherPaths>,
    pub(super) layout: StorageLayout,
    pub(super) mc_version: String,
    pub(super) instance_name: String,
    pub(super) selection: LoaderInstallSelection,
}

/// Loader 安装阶段共享的执行上下文。
struct LoaderExecContext<'a> {
    service: &'a LoaderService,
    layout: &'a StorageLayout,
    mc_version: &'a str,
    cancel: &'a CancellationToken,
    tx: &'a ThrottledSender<InstallTaskEvent>,
}

/// OptiFine 安装目标参数。
struct OptiFineInstallTarget<'a> {
    optifine_version: &'a str,
    is_forge_coexist: bool,
    mods_dir: &'a Path,
    instance_id: &'a str,
    binding: Option<InstanceBinding>,
}

/// 依次执行原版客户端、主加载器与可选 OptiFine 安装，并通过节流通道汇报进度。
pub(super) async fn execute_combined_install(
    req: CombinedInstallRequest,
    cancel: CancellationToken,
    tx: ThrottledSender<InstallTaskEvent>,
) -> silex_core::Result<String> {
    let CombinedInstallRequest {
        config,
        paths,
        layout,
        mc_version,
        instance_name,
        selection,
    } = req;
    let client = build_http_client(&HttpClientOptions::from_app_config(&config))?;
    let mirror: Arc<dyn MirrorProvider> = Arc::new(DefaultMirrorProvider::from_app_config(&config));
    let dl_cfg = DownloaderConfig {
        max_concurrency: config.max_concurrent_downloads.max(1),
        ..DownloaderConfig::default()
    };

    let vanilla = VanillaInstaller::new(client.clone(), Arc::clone(&mirror), dl_cfg.clone())?;
    let mut vanilla_opts =
        InstallOptions::for_storage(layout.clone()).with_instance_name(instance_name);
    if let Some(p) = paths {
        vanilla_opts =
            vanilla_opts.with_manifest_cache_path(p.cache_dir.join("version_manifest_v2.json"));
    }
    let tx_vanilla = tx.clone();
    let vanilla_cb = Arc::new(move |event: InstallEvent| {
        let _ = tx_vanilla.try_send(InstallTaskEvent::Vanilla(event));
    });
    let report = vanilla
        .install_version(&mc_version, &vanilla_opts, cancel.clone(), Some(vanilla_cb))
        .await?;
    let instance = report.instance.ok_or_else(|| CoreError::InvalidConfig {
        detail: "missing initialized instance record after vanilla install".to_owned(),
    })?;
    let instance_id = instance.manifest.id;
    let instance_dir = instance.instance_dir;

    if selection.primary.is_some() || selection.optifine.is_some() {
        let service = LoaderService::new(client.clone(), Arc::clone(&mirror), dl_cfg)?;
        let exec_ctx = LoaderExecContext {
            service: &service,
            layout: &layout,
            mc_version: &mc_version,
            cancel: &cancel,
            tx: &tx,
        };

        if let Some((kind, loader_ver)) = &selection.primary {
            let detail = format!("{} {loader_ver}", loader_display_name(*kind));
            let _ = tx.try_send(InstallTaskEvent::Stage(
                DownloadTaskStage::InstallingLoader,
                Some(detail),
            ));
            let primary_binding = InstanceBinding::new(layout.clone(), instance_id.clone());
            install_primary_loader(&exec_ctx, *kind, loader_ver, primary_binding).await?;

            if *kind == LoaderKind::Fabric {
                let _ = tx.try_send(InstallTaskEvent::Stage(
                    DownloadTaskStage::InstallingContent,
                    Some("Fabric API".to_owned()),
                ));
                let mr_client = ModrinthClient::new(client).with_mirror_provider(mirror);
                install_default_fabric_api(mr_client, &layout, &mc_version, &instance_id, &cancel)
                    .await?;
            }
        }

        if let Some(of_ver) = &selection.optifine {
            let is_forge_coexist = matches!(selection.primary, Some((LoaderKind::Forge, _)));
            let _ = tx.try_send(InstallTaskEvent::Stage(
                DownloadTaskStage::InstallingLoader,
                Some(format!("OptiFine {of_ver}")),
            ));
            let mods_dir = instance_dir.join("mods");
            let of_binding = (!is_forge_coexist)
                .then(|| InstanceBinding::new(layout.clone(), instance_id.clone()));
            install_optifine(
                &exec_ctx,
                OptiFineInstallTarget {
                    optifine_version: of_ver,
                    is_forge_coexist,
                    mods_dir: &mods_dir,
                    instance_id: &instance_id,
                    binding: of_binding,
                },
            )
            .await?;
        }
    }

    let _ = tx.try_send(InstallTaskEvent::Completed);
    Ok(instance_id)
}

async fn install_primary_loader(
    ctx: &LoaderExecContext<'_>,
    kind: LoaderKind,
    loader_ver: &str,
    binding: InstanceBinding,
) -> silex_core::Result<()> {
    let tx_cb = ctx.tx.clone();
    let cancel = ctx.cancel.clone();
    match kind {
        LoaderKind::Fabric => {
            let opts = FabricInstallOptions::for_storage(ctx.layout, RuleContext::current())
                .with_instance_binding(binding);
            let cb = Arc::new(move |ev: FabricInstallEvent| match ev {
                FabricInstallEvent::DownloadingLibraries { total_libraries } => {
                    let _ = tx_cb.try_send(InstallTaskEvent::FilesTotal(total_libraries));
                }
                FabricInstallEvent::DownloadProgress(p) => {
                    let _ = tx_cb.try_send(InstallTaskEvent::DownloadProgress(p));
                }
                _ => {}
            });
            ctx.service
                .fabric()
                .install(ctx.mc_version, loader_ver, &opts, cancel, Some(cb))
                .await?;
        }
        LoaderKind::NeoForge => {
            let java = detect_java_for_version(ctx.layout, ctx.mc_version).await?;
            let opts =
                NeoForgeInstallOptions::for_storage(ctx.layout, java, RuleContext::current())
                    .with_instance_binding(binding);
            let cb = Arc::new(move |ev: NeoForgeInstallEvent| match ev {
                NeoForgeInstallEvent::DownloadingLibraries { total_libraries } => {
                    let _ = tx_cb.try_send(InstallTaskEvent::FilesTotal(total_libraries));
                }
                NeoForgeInstallEvent::DownloadProgress(p) => {
                    let _ = tx_cb.try_send(InstallTaskEvent::DownloadProgress(p));
                }
                NeoForgeInstallEvent::Processor(_) => {
                    let _ = tx_cb.try_send(InstallTaskEvent::Stage(
                        DownloadTaskStage::RunningProcessor,
                        Some("NeoForge".to_owned()),
                    ));
                }
                _ => {}
            });
            ctx.service
                .neoforge()
                .install(ctx.mc_version, loader_ver, &opts, cancel, Some(cb))
                .await?;
        }
        LoaderKind::Forge => {
            let java = detect_java_for_version(ctx.layout, ctx.mc_version).await?;
            let opts = ForgeInstallOptions::for_storage(ctx.layout, java, RuleContext::current())
                .with_instance_binding(binding);
            let cb = Arc::new(move |ev: ForgeInstallEvent| match ev {
                ForgeInstallEvent::DownloadingLibraries { total_libraries } => {
                    let _ = tx_cb.try_send(InstallTaskEvent::FilesTotal(total_libraries));
                }
                ForgeInstallEvent::DownloadProgress(p) => {
                    let _ = tx_cb.try_send(InstallTaskEvent::DownloadProgress(p));
                }
                ForgeInstallEvent::Processor(_) => {
                    let _ = tx_cb.try_send(InstallTaskEvent::Stage(
                        DownloadTaskStage::RunningProcessor,
                        Some("Forge".to_owned()),
                    ));
                }
                _ => {}
            });
            ctx.service
                .forge()
                .install(ctx.mc_version, loader_ver, &opts, cancel, Some(cb))
                .await?;
        }
        LoaderKind::Vanilla | LoaderKind::OptiFine => {}
    }
    Ok(())
}

async fn install_optifine(
    ctx: &LoaderExecContext<'_>,
    target: OptiFineInstallTarget<'_>,
) -> silex_core::Result<()> {
    let (of_type, patch) = LoaderService::parse_optifine_version(target.optifine_version)?;
    let mode = if target.is_forge_coexist {
        OptiFineInstallMode::ForgeMod {
            mods_dir: target.mods_dir.to_path_buf(),
        }
    } else {
        let java = detect_java_for_version(ctx.layout, ctx.mc_version).await?;
        OptiFineInstallMode::Standalone {
            java_executable: java,
        }
    };
    let mut opts = OptiFineInstallOptions::for_storage(ctx.layout, mode);
    if let Some(binding) = target.binding {
        opts = opts.with_instance_binding(binding);
    }
    let tx_cb = ctx.tx.clone();
    let cb = Arc::new(move |ev: OptiFineInstallEvent| match ev {
        OptiFineInstallEvent::RunningPatcher => {
            let _ = tx_cb.try_send(InstallTaskEvent::Stage(
                DownloadTaskStage::RunningProcessor,
                Some("OptiFine".to_owned()),
            ));
        }
        OptiFineInstallEvent::DownloadProgress(p) => {
            let _ = tx_cb.try_send(InstallTaskEvent::DownloadProgress(p));
        }
        _ => {}
    });
    ctx.service
        .optifine()
        .install(
            silex_core::loader::OptiFineTarget {
                mc_version: ctx.mc_version,
                optifine_type: &of_type,
                patch: &patch,
            },
            &opts,
            ctx.cancel.clone(),
            Some(cb),
        )
        .await?;

    if target.is_forge_coexist {
        let layout_sync = ctx.layout.clone();
        let inst_sync = target.instance_id.to_owned();
        drop(
            tokio::task::spawn_blocking(move || match ResourceManager::open(layout_sync) {
                Ok(mgr) => {
                    if let Err(err) = mgr.sync_instance(&inst_sync) {
                        tracing::warn!(
                            instance_id = %inst_sync,
                            error = %err,
                            "Forge 共存安装后同步实例资源索引失败"
                        );
                    }
                }
                Err(err) => {
                    tracing::warn!(
                        instance_id = %inst_sync,
                        error = %err,
                        "Forge 共存安装后打开资源管理器失败"
                    );
                }
            })
            .await,
        );
    }
    Ok(())
}

/// 安装 Fabric 实例时自动从 Modrinth 拉取并安装适配当前 MC 版本的最新版 Fabric API。
async fn install_default_fabric_api(
    mr_client: ModrinthClient,
    layout: &StorageLayout,
    mc_version: &str,
    instance_id: &str,
    cancel: &CancellationToken,
) -> silex_core::Result<()> {
    if cancel.is_cancelled() {
        return Err(CoreError::Cancelled);
    }

    let query = ListVersionsQuery {
        loaders: vec!["fabric".to_owned()],
        game_versions: vec![mc_version.to_owned()],
        featured: None,
        include_changelog: Some(false),
    };
    let versions = match mr_client
        .list_project_versions("fabric-api", &query, cancel.clone())
        .await
    {
        Ok(list) => list,
        Err(err) if err.is_cancelled() => return Err(CoreError::Cancelled),
        Err(err) => {
            tracing::warn!(mc_version, error = %err, "skip default Fabric API: query failed");
            return Ok(());
        }
    };

    let Some(version) = versions
        .iter()
        .find(|v| v.version_type == VersionType::Release)
        .or_else(|| versions.first())
    else {
        tracing::warn!(mc_version, "skip default Fabric API: no compatible release");
        return Ok(());
    };

    let Ok(mgr) = ResourceManager::open(layout.clone()).inspect_err(
        |err| tracing::warn!(error = %err, "skip default Fabric API: open store failed"),
    ) else {
        return Ok(());
    };
    let installer = ModrinthInstaller::new(mr_client, mgr);
    let opts = ModrinthInstallOptions {
        game_version: Some(mc_version.to_owned()),
        loader: Some("fabric".to_owned()),
        resolve_required_dependencies: false,
        lookup_existing_hashes_online: false,
        root_file_name: None,
    };
    let target = InstallTarget::InstanceDir {
        instance_id: instance_id.to_owned(),
        kind: ResourceKind::Mod,
    };
    match installer
        .install_version(version, &target, &opts, cancel.clone())
        .await
    {
        Ok(_) => Ok(()),
        Err(err) if err.is_cancelled() => Err(CoreError::Cancelled),
        Err(err) => {
            tracing::warn!(mc_version, version_id = %version.id, error = %err, "skip default Fabric API: install failed");
            Ok(())
        }
    }
}

async fn detect_java_for_version(
    layout: &StorageLayout,
    mc_version: &str,
) -> silex_core::Result<PathBuf> {
    let versions_dir = layout.shared_versions_dir();
    let runtimes_dir = layout.shared_runtimes_dir();
    let ver = mc_version.to_owned();
    tokio::task::spawn_blocking(move || {
        let meta = resolve_version_metadata(&versions_dir, &ver)?;
        let required = meta.required_java_major_version();
        let javas = detect_all_javas(&runtimes_dir)?;
        let found = select_java_for_version(&javas, required)?;
        Ok(found.executable.clone())
    })
    .await
    .map_err(|err| CoreError::InvalidConfig {
        detail: err.to_string(),
    })?
}

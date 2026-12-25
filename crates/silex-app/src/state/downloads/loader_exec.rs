//! 联合安装后台执行管线（原版 -> 主 Loader -> Processor -> OptiFine 与自动纳管）。

use std::path::{Path, PathBuf};
use std::sync::Arc;

use silex_content::store::ResourceManager;
use silex_core::CoreError;
use silex_core::config::{AppConfig, LauncherPaths, StorageLayout};
use silex_core::instance::LoaderKind;
use silex_core::java::{JavaDetector, SystemJavaDetector, select_java_for_version};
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

use crate::state::downloads::loader::{
    InstallTaskEvent, LoaderInstallSelection, loader_display_name,
};
use crate::state::downloads::task::DownloadTaskStage;
use crate::state::throttle::ThrottledSender;

/// 依次执行原版客户端、主加载器与可选 OptiFine 安装，并通过节流通道汇报进度。
#[allow(clippy::too_many_arguments)]
pub(super) async fn execute_combined_install(
    config: AppConfig,
    paths: Option<LauncherPaths>,
    layout: StorageLayout,
    mc_version: String,
    instance_name: String,
    selection: LoaderInstallSelection,
    cancel: CancellationToken,
    tx: ThrottledSender<InstallTaskEvent>,
) -> silex_core::Result<()> {
    let client = build_http_client(&HttpClientOptions::from_app_config(&config))?;
    let mirror: Arc<dyn MirrorProvider> =
        Arc::new(DefaultMirrorProvider::new(config.mirror.clone()));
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
    let instance_id = instance.manifest.id.clone();

    if selection.primary.is_some() || selection.optifine.is_some() {
        let service = LoaderService::new(client, mirror, dl_cfg)?;
        let binding = InstanceBinding::new(layout.clone(), instance_id.clone());

        if let Some((kind, loader_ver)) = &selection.primary {
            let detail = format!("{} {loader_ver}", loader_display_name(*kind));
            let _ = tx.try_send(InstallTaskEvent::Stage(
                DownloadTaskStage::InstallingLoader,
                Some(detail),
            ));
            install_primary_loader(
                &service,
                &layout,
                &mc_version,
                *kind,
                loader_ver,
                binding.clone(),
                &cancel,
                &tx,
            )
            .await?;
        }

        if let Some(of_ver) = &selection.optifine {
            let is_forge_coexist = matches!(selection.primary, Some((LoaderKind::Forge, _)));
            let _ = tx.try_send(InstallTaskEvent::Stage(
                DownloadTaskStage::InstallingLoader,
                Some(format!("OptiFine {of_ver}")),
            ));
            let mods_dir = instance.instance_dir.join("mods");
            install_optifine(
                &service,
                &layout,
                &mc_version,
                of_ver,
                is_forge_coexist,
                &mods_dir,
                &instance_id,
                binding,
                &cancel,
                &tx,
            )
            .await?;
        }
    }

    let _ = tx.try_send(InstallTaskEvent::Completed);
    Ok(())
}

#[allow(clippy::too_many_arguments)]
async fn install_primary_loader(
    service: &LoaderService,
    layout: &StorageLayout,
    mc_version: &str,
    kind: LoaderKind,
    loader_ver: &str,
    binding: InstanceBinding,
    cancel: &CancellationToken,
    tx: &ThrottledSender<InstallTaskEvent>,
) -> silex_core::Result<()> {
    match kind {
        LoaderKind::Fabric => {
            let opts = FabricInstallOptions::for_storage(layout, RuleContext::current())
                .with_instance_binding(binding);
            let tx_cb = tx.clone();
            let cb = Arc::new(move |ev: FabricInstallEvent| match ev {
                FabricInstallEvent::DownloadingLibraries { total_libraries } => {
                    let _ = tx_cb.try_send(InstallTaskEvent::FilesTotal(total_libraries));
                }
                FabricInstallEvent::DownloadProgress(p) => {
                    let _ = tx_cb.try_send(InstallTaskEvent::DownloadProgress(p));
                }
                _ => {}
            });
            service
                .fabric()
                .install(mc_version, loader_ver, &opts, cancel.clone(), Some(cb))
                .await?;
        }
        LoaderKind::NeoForge => {
            let java = detect_java_for_version(layout, mc_version).await?;
            let opts = NeoForgeInstallOptions::for_storage(layout, java, RuleContext::current())
                .with_instance_binding(binding);
            let tx_cb = tx.clone();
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
            service
                .neoforge()
                .install(mc_version, loader_ver, &opts, cancel.clone(), Some(cb))
                .await?;
        }
        LoaderKind::Forge => {
            let java = detect_java_for_version(layout, mc_version).await?;
            let opts = ForgeInstallOptions::for_storage(layout, java, RuleContext::current())
                .with_instance_binding(binding);
            let tx_cb = tx.clone();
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
            service
                .forge()
                .install(mc_version, loader_ver, &opts, cancel.clone(), Some(cb))
                .await?;
        }
        LoaderKind::Vanilla | LoaderKind::OptiFine => {}
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
async fn install_optifine(
    service: &LoaderService,
    layout: &StorageLayout,
    mc_version: &str,
    optifine_version: &str,
    is_forge_coexist: bool,
    mods_dir: &Path,
    instance_id: &str,
    binding: InstanceBinding,
    cancel: &CancellationToken,
    tx: &ThrottledSender<InstallTaskEvent>,
) -> silex_core::Result<()> {
    let (of_type, patch) = LoaderService::parse_optifine_version(optifine_version)?;
    let mode = if is_forge_coexist {
        OptiFineInstallMode::ForgeMod {
            mods_dir: mods_dir.to_path_buf(),
        }
    } else {
        let java = detect_java_for_version(layout, mc_version).await?;
        OptiFineInstallMode::Standalone {
            java_executable: java,
        }
    };
    let mut opts = OptiFineInstallOptions::for_storage(layout, mode, RuleContext::current());
    if !is_forge_coexist {
        opts = opts.with_instance_binding(binding);
    }
    let tx_cb = tx.clone();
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
    service
        .optifine()
        .install(
            mc_version,
            &of_type,
            &patch,
            &opts,
            cancel.clone(),
            Some(cb),
        )
        .await?;

    if is_forge_coexist {
        let layout_sync = layout.clone();
        let inst_sync = instance_id.to_owned();
        let _ = tokio::task::spawn_blocking(move || {
            if let Ok(mgr) = ResourceManager::open(layout_sync) {
                let _ = mgr.sync_instance(&inst_sync);
            }
        })
        .await;
    }
    Ok(())
}

async fn detect_java_for_version(
    layout: &StorageLayout,
    mc_version: &str,
) -> silex_core::Result<PathBuf> {
    let versions_dir = layout.shared_versions_dir();
    let ver = mc_version.to_owned();
    tokio::task::spawn_blocking(move || {
        let meta = resolve_version_metadata(&versions_dir, &ver)?;
        let required = meta.required_java_major_version();
        let javas = SystemJavaDetector.detect()?;
        let found = select_java_for_version(&javas, required)?;
        Ok(found.executable.clone())
    })
    .await
    .map_err(|err| CoreError::InvalidConfig {
        detail: err.to_string(),
    })?
}

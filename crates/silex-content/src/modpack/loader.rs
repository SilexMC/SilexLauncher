//! `.mrpack` 导入期间的原版游戏与 Mod Loader 自动安装辅助模块。

use std::path::{Path, PathBuf};
use std::sync::Arc;

use silex_core::instance::{LoaderKind, LoaderSpec};
use silex_core::java::{JavaDetector, SystemJavaDetector, select_java_for_version};
use silex_core::loader::{
    FabricInstallOptions, ForgeInstallOptions, InstanceBinding, LoaderInstallRequest,
    LoaderService, NeoForgeInstallOptions,
};
use silex_core::minecraft::{InstallOptions, RuleContext, VanillaInstaller, VersionMetadata};
use silex_core::net::{DefaultMirrorProvider, MirrorPolicy, MirrorProvider};
use tokio_util::sync::CancellationToken;

use crate::error::{ContentError, Result};
use crate::modpack::model::MrpackImportOptions;
use crate::store::ResourceManager;

/// 原版游戏与 Mod Loader 安装请求参数。
pub(super) struct GameLoaderInstallRequest<'a> {
    pub resources: &'a ResourceManager,
    pub http_client: &'a reqwest::Client,
    pub instance_id: &'a str,
    pub mc_version: &'a str,
    pub loader: &'a LoaderSpec,
    pub options: &'a MrpackImportOptions,
    pub cancel: &'a CancellationToken,
}

/// 通过 `silex-core` 安装对应原版游戏与 Mod Loader 并绑定目标实例。
pub(super) async fn install_game_and_loader(req: GameLoaderInstallRequest<'_>) -> Result<()> {
    let GameLoaderInstallRequest {
        resources,
        http_client,
        instance_id,
        mc_version,
        loader,
        options,
        cancel,
    } = req;
    let layout = resources.layout();
    let mirror: Arc<dyn MirrorProvider> = options.mirror.as_ref().map_or_else(
        || Arc::new(DefaultMirrorProvider::new(MirrorPolicy::default())) as Arc<dyn MirrorProvider>,
        Arc::clone,
    );

    let vanilla_installer = VanillaInstaller::new(
        http_client.clone(),
        Arc::clone(&mirror),
        options.downloader_config.clone(),
    )?;
    let mut vanilla_opts = match &options.vanilla_options {
        Some(opts) => {
            let mut cloned = opts.clone();
            cloned.minecraft_dir = layout.shared_dir();
            cloned.storage_layout = Some(layout.clone());
            cloned
        }
        None => InstallOptions::for_storage(layout.clone()),
    };
    vanilla_opts.auto_init_instance = false;
    vanilla_installer
        .install_version(mc_version, &vanilla_opts, cancel.clone(), None)
        .await?;

    if loader.kind == LoaderKind::Vanilla {
        return Ok(());
    }

    let loader_version = loader
        .version
        .as_deref()
        .ok_or_else(|| ContentError::Modpack {
            detail: format!("loader {:?} is missing version", loader.kind),
        })?;
    let service = LoaderService::new(
        http_client.clone(),
        mirror,
        options.downloader_config.clone(),
    )?;
    let binding = InstanceBinding::new(layout.clone(), instance_id);
    let rule_ctx = RuleContext::current();

    let request = match loader.kind {
        LoaderKind::Fabric => LoaderInstallRequest::Fabric {
            mc_version: mc_version.to_owned(),
            loader_version: loader_version.to_owned(),
            options: FabricInstallOptions::for_storage(layout, rule_ctx)
                .with_instance_binding(binding),
        },
        LoaderKind::NeoForge => {
            let java_exe = resolve_java_for_loader_async(
                options.java_executable.as_deref(),
                layout,
                mc_version,
            )
            .await?;
            LoaderInstallRequest::NeoForge {
                mc_version: mc_version.to_owned(),
                loader_version: loader_version.to_owned(),
                options: NeoForgeInstallOptions::for_storage(layout, java_exe, rule_ctx)
                    .with_instance_binding(binding),
            }
        }
        LoaderKind::Forge => {
            let java_exe = resolve_java_for_loader_async(
                options.java_executable.as_deref(),
                layout,
                mc_version,
            )
            .await?;
            LoaderInstallRequest::Forge {
                mc_version: mc_version.to_owned(),
                loader_version: loader_version.to_owned(),
                options: ForgeInstallOptions::for_storage(layout, java_exe, rule_ctx)
                    .with_instance_binding(binding),
            }
        }
        other => {
            return Err(ContentError::Modpack {
                detail: format!("unsupported mrpack loader: {other:?}"),
            });
        }
    };

    service.install(request, cancel.clone(), None).await?;
    Ok(())
}

async fn resolve_java_for_loader_async(
    explicit: Option<&Path>,
    layout: &silex_core::config::StorageLayout,
    mc_version: &str,
) -> Result<PathBuf> {
    if let Some(path) = explicit {
        return Ok(path.to_path_buf());
    }
    let layout = layout.clone();
    let mc_version = mc_version.to_owned();
    tokio::task::spawn_blocking(move || resolve_java_for_loader(&layout, &mc_version))
        .await
        .map_err(|err| ContentError::Modpack {
            detail: format!("blocking java resolution task failed: {err}"),
        })?
}

fn resolve_java_for_loader(
    layout: &silex_core::config::StorageLayout,
    mc_version: &str,
) -> Result<PathBuf> {
    let meta_path = layout
        .shared_versions_dir()
        .join(mc_version)
        .join(format!("{mc_version}.json"));
    let required_major = VersionMetadata::load_from_file(&meta_path)
        .ok()
        .map(|m| m.required_java_major_version())
        .unwrap_or(17);
    let installs = SystemJavaDetector.detect()?;
    let best = select_java_for_version(&installs, required_major)?;
    Ok(best.executable.clone())
}

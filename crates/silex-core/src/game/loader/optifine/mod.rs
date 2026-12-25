//! OptiFine 安装器（支持独立补丁版本模式与 Forge 共存模组模式）。

mod metadata;
mod patcher;
mod types;

use std::path::Path;
use std::sync::Arc;

use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use crate::error::{CoreError, Result};
use crate::game::loader::common::ensure_parent_minecraft_jar;
use crate::game::loader::exec::TempWorkDirGuard;
use crate::game::loader::processor::join_safe_relative_path;
use crate::game::loader::{fetch_text_with_mirror, io_err, validate_safe_id};
use crate::platform::net::{
    DownloadProgressEvent, DownloadTask, Downloader, DownloaderConfig, MirrorProvider,
    ProgressCallback, ResourceKind,
};

pub(crate) use types::is_optifine_prerelease;
pub use types::{
    LAUNCHWRAPPER_LEGACY_COORD, LAUNCHWRAPPER_LEGACY_VERSION, OPTIFINE_BMCLAPI_BASE_URL,
    OptiFineInstallEvent, OptiFineInstallMode, OptiFineInstallOptions, OptiFineInstallReport,
    OptiFineProgressCallback, OptiFineVersionEntry, parse_optifine_version_list,
    split_optifine_version,
};

use metadata::{finalize_standalone_metadata, prepare_launchwrapper};
use patcher::run_optifine_patcher;

/// OptiFine 安装器。
#[derive(Clone)]
pub struct OptiFineInstaller {
    client: reqwest::Client,
    mirror: Arc<dyn MirrorProvider>,
    downloader: Downloader,
}

impl OptiFineInstaller {
    /// 使用共享 HTTP 客户端、镜像源路由器与下载器配置构造 OptiFine 安装器。
    pub fn new(
        client: reqwest::Client,
        mirror: Arc<dyn MirrorProvider>,
        downloader_config: DownloaderConfig,
    ) -> Result<Self> {
        let downloader = Downloader::new(client.clone(), Arc::clone(&mirror), downloader_config)?;
        Ok(Self::with_downloader(client, mirror, downloader))
    }

    /// 复用外部共享 [`Downloader`] 构造 OptiFine 安装器。
    pub(crate) fn with_downloader(
        client: reqwest::Client,
        mirror: Arc<dyn MirrorProvider>,
        downloader: Downloader,
    ) -> Self {
        Self {
            client,
            mirror,
            downloader,
        }
    }

    /// 查询兼容指定 Minecraft 版本的 OptiFine 列表（默认走 BMCLAPI 镜像）。
    pub async fn list_versions(
        &self,
        mc_version: &str,
        api_base_url: Option<&str>,
        cancel: CancellationToken,
    ) -> Result<Vec<OptiFineVersionEntry>> {
        validate_safe_id("minecraft version", mc_version)?;
        let base = api_base_url
            .unwrap_or(OPTIFINE_BMCLAPI_BASE_URL)
            .trim_end_matches('/');
        let url = format!("{base}/optifine/{mc_version}");
        let body = fetch_text_with_mirror(
            &self.client,
            self.mirror.as_ref(),
            ResourceKind::LoaderMetadata,
            &url,
            &cancel,
        )
        .await?;

        parse_optifine_version_list(mc_version, &body, base)
    }

    /// 安装 OptiFine（独立补丁模式或 Forge 共存模组模式）。
    pub async fn install(
        &self,
        mc_version: &str,
        optifine_type: &str,
        patch: &str,
        options: &OptiFineInstallOptions,
        cancel: CancellationToken,
        progress: Option<OptiFineProgressCallback>,
    ) -> Result<OptiFineInstallReport> {
        validate_safe_id("minecraft version", mc_version)?;
        validate_safe_id("optifine type", optifine_type)?;
        validate_safe_id("optifine patch", patch)?;
        if let Some(custom_id) = &options.custom_version_id {
            validate_safe_id("custom optifine version id", custom_id)?;
        }
        if cancel.is_cancelled() {
            return Err(CoreError::Cancelled);
        }

        let api_base = options.api_base_url.trim_end_matches('/');
        let download_url = format!("{api_base}/optifine/{mc_version}/{optifine_type}/{patch}");
        let version_label = format!("{optifine_type}_{patch}");
        let dl_cb = wrap_download_cb(progress.as_ref());

        emit_event(
            progress.as_ref(),
            OptiFineInstallEvent::DownloadingPackage {
                version: version_label.clone(),
            },
        );

        let ctx = OptiFineInstallCtx {
            mc_version,
            optifine_type,
            patch,
            version_label: &version_label,
            download_url: &download_url,
            cancel,
            dl_cb,
            progress: progress.as_ref(),
        };

        match &options.mode {
            OptiFineInstallMode::ForgeMod { mods_dir } => {
                self.install_forge_mod(&ctx, mods_dir).await
            }
            OptiFineInstallMode::Standalone { java_executable } => {
                self.install_standalone(&ctx, java_executable, options)
                    .await
            }
        }
    }

    async fn install_forge_mod(
        &self,
        ctx: &OptiFineInstallCtx<'_>,
        mods_dir: &Path,
    ) -> Result<OptiFineInstallReport> {
        tokio::fs::create_dir_all(mods_dir)
            .await
            .map_err(|source| io_err(mods_dir, source))?;
        let file_name = format!(
            "OptiFine_{}_{}_{}.jar",
            ctx.mc_version, ctx.optifine_type, ctx.patch
        );
        validate_safe_id("optifine mod filename", &file_name)?;
        let target_path = mods_dir.join(file_name);
        let task = DownloadTask::new(ResourceKind::Library, ctx.download_url, &target_path);
        self.downloader
            .download_file(&task, ctx.cancel.clone(), ctx.dl_cb.clone())
            .await?;

        emit_event(
            ctx.progress,
            OptiFineInstallEvent::Completed {
                version_id: None,
                mod_jar_path: Some(target_path.clone()),
            },
        );

        Ok(OptiFineInstallReport {
            mc_version: ctx.mc_version.to_owned(),
            optifine_type: ctx.optifine_type.to_owned(),
            patch: ctx.patch.to_owned(),
            version_id: None,
            version_json_path: None,
            patched_library_path: None,
            mod_jar_path: Some(target_path),
            launchwrapper_coord: None,
            instance: None,
        })
    }

    async fn install_standalone(
        &self,
        ctx: &OptiFineInstallCtx<'_>,
        java_executable: &Path,
        options: &OptiFineInstallOptions,
    ) -> Result<OptiFineInstallReport> {
        let minecraft_jar_path =
            ensure_parent_minecraft_jar(&options.shared_dir, ctx.mc_version).await?;

        let work_dir =
            std::env::temp_dir().join(format!("silex-optifine-{}", Uuid::new_v4().simple()));
        tokio::fs::create_dir_all(&work_dir)
            .await
            .map_err(|source| io_err(&work_dir, source))?;
        let _cleanup = TempWorkDirGuard(work_dir.clone());

        let installer_jar_path = work_dir.join("optifine-installer.jar");
        let pkg_task =
            DownloadTask::new(ResourceKind::Library, ctx.download_url, &installer_jar_path);
        self.downloader
            .download_file(&pkg_task, ctx.cancel.clone(), ctx.dl_cb.clone())
            .await?;

        let libraries_dir = options.shared_dir.join("libraries");
        let launchwrapper_coord = prepare_launchwrapper(
            &self.downloader,
            &installer_jar_path,
            &libraries_dir,
            &options.libraries_base_url,
            &ctx.cancel,
            ctx.dl_cb.clone(),
            ctx.progress,
        )
        .await?;

        let optifine_lib_coord = format!(
            "optifine:OptiFine:{}_{}_{}",
            ctx.mc_version, ctx.optifine_type, ctx.patch
        );
        let patched_rel = format!(
            "optifine/OptiFine/{mc}_{ty}_{p}/OptiFine-{mc}_{ty}_{p}.jar",
            mc = ctx.mc_version,
            ty = ctx.optifine_type,
            p = ctx.patch
        );
        let patched_library_path = join_safe_relative_path(&libraries_dir, &patched_rel)?;

        emit_event(ctx.progress, OptiFineInstallEvent::RunningPatcher);
        run_optifine_patcher(
            java_executable,
            &options.shared_dir,
            &installer_jar_path,
            &minecraft_jar_path,
            &patched_library_path,
            &options.sanitizer,
            &ctx.cancel,
        )
        .await?;

        let version_id = options.custom_version_id.clone().unwrap_or_else(|| {
            format!(
                "{}-OptiFine_{}_{}",
                ctx.mc_version, ctx.optifine_type, ctx.patch
            )
        });
        let (version_json_path, instance) = finalize_standalone_metadata(
            ctx.mc_version,
            ctx.version_label,
            options,
            &version_id,
            &optifine_lib_coord,
            &launchwrapper_coord,
            ctx.progress,
        )
        .await?;

        emit_event(
            ctx.progress,
            OptiFineInstallEvent::Completed {
                version_id: Some(version_id.clone()),
                mod_jar_path: None,
            },
        );

        Ok(OptiFineInstallReport {
            mc_version: ctx.mc_version.to_owned(),
            optifine_type: ctx.optifine_type.to_owned(),
            patch: ctx.patch.to_owned(),
            version_id: Some(version_id),
            version_json_path: Some(version_json_path),
            patched_library_path: Some(patched_library_path),
            mod_jar_path: None,
            launchwrapper_coord: Some(launchwrapper_coord),
            instance,
        })
    }
}

struct OptiFineInstallCtx<'a> {
    mc_version: &'a str,
    optifine_type: &'a str,
    patch: &'a str,
    version_label: &'a str,
    download_url: &'a str,
    cancel: CancellationToken,
    dl_cb: Option<ProgressCallback>,
    progress: Option<&'a OptiFineProgressCallback>,
}

pub(super) fn emit_event(callback: Option<&OptiFineProgressCallback>, event: OptiFineInstallEvent) {
    if let Some(cb) = callback {
        cb(event);
    }
}

fn wrap_download_cb(callback: Option<&OptiFineProgressCallback>) -> Option<ProgressCallback> {
    callback.map(|cb| {
        let cb = Arc::clone(cb);
        Arc::new(move |event: DownloadProgressEvent| {
            cb(OptiFineInstallEvent::DownloadProgress(event));
        }) as ProgressCallback
    })
}

//! Fabric Loader 版本查询、profile JSON 落盘与依赖库并发安装器。

use std::path::PathBuf;
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use tokio_util::sync::CancellationToken;

use crate::error::{CoreError, Result};
use crate::game::loader::{
    InstanceBinding, fetch_text_with_mirror, validate_safe_id, write_text_atomic,
};
use crate::instance::{InstanceManager, InstanceRecord, LoaderKind, LoaderSpec};
use crate::minecraft::{
    RuleContext, VersionMetadata, extract_library_download_tasks, resolve_libraries,
};
use crate::net::{
    DownloadProgressEvent, Downloader, DownloaderConfig, MirrorProvider, ProgressCallback,
    ResourceKind,
};
use crate::platform::config::StorageLayout;

/// Fabric 官方 Meta API 基址。
pub const FABRIC_META_BASE_URL: &str = "https://meta.fabricmc.net";

/// Fabric Loader 版本信息。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FabricLoaderVersion {
    /// Loader 版本号（如 `0.16.10`）。
    pub version: String,
    /// 构建号（可选）。
    #[serde(default)]
    pub build: Option<u64>,
    /// Maven 坐标。
    pub maven: String,
    /// 是否为稳定版。
    #[serde(default)]
    pub stable: bool,
}

/// Fabric Intermediary 映射版本信息。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FabricIntermediaryVersion {
    /// Intermediary 版本号（通常等于 MC 版本号）。
    pub version: String,
    /// Maven 坐标。
    pub maven: String,
    /// 是否为稳定版。
    #[serde(default)]
    pub stable: bool,
}

/// Fabric Meta API 返回的单个兼容组合条目。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FabricLoaderEntry {
    /// Fabric Loader 信息。
    pub loader: FabricLoaderVersion,
    /// 对应的 Intermediary 映射信息。
    pub intermediary: FabricIntermediaryVersion,
}

/// Fabric 安装阶段事件。
#[derive(Debug, Clone)]
pub enum FabricInstallEvent {
    /// 正在从 Meta API 拉取 profile JSON。
    FetchingProfile {
        /// 目标 MC 版本号。
        mc_version: String,
        /// 目标 Fabric Loader 版本号。
        loader_version: String,
    },
    /// 正在写入版本 JSON 到 `shared/versions/`。
    WritingVersionMetadata {
        /// 最终生成或覆盖的版本 ID。
        version_id: String,
    },
    /// 正在并发下载 Fabric Maven 依赖库。
    DownloadingLibraries {
        /// 去重后的依赖库下载任务数。
        total_libraries: usize,
    },
    /// 底层单文件下载进度透传。
    DownloadProgress(DownloadProgressEvent),
    /// 安装完成。
    Completed {
        /// 最终版本 ID。
        version_id: String,
        /// 总依赖库数量。
        total_libraries: usize,
        /// 本次实际下载数量。
        downloaded_libraries: usize,
        /// 命中校验跳过数量。
        skipped_libraries: usize,
    },
}

/// Fabric 安装进度回调类型。
pub type FabricProgressCallback = Arc<dyn Fn(FabricInstallEvent) + Send + Sync>;

/// Fabric 安装选项。
#[derive(Debug, Clone)]
pub struct FabricInstallOptions {
    /// 方案 A 共享资产目录（`<silex_root>/shared`）。
    pub shared_dir: PathBuf,
    /// 规则评估上下文（用于筛选平台依赖库）。
    pub rule_context: RuleContext,
    /// 可选自定义输出版本 ID；为空时使用 profile JSON 自带的 `id`。
    pub custom_version_id: Option<String>,
    /// Meta API 基址（默认 [`FABRIC_META_BASE_URL`]，便于测试注入 mock 地址）。
    pub meta_base_url: String,
    /// 可选：安装完成后自动绑定至指定独立实例。
    pub bind_instance: Option<InstanceBinding>,
}

impl FabricInstallOptions {
    /// 基于方案 A [`StorageLayout`] 构造默认 Fabric 安装选项。
    pub fn for_storage(layout: &StorageLayout, rule_context: RuleContext) -> Self {
        Self {
            shared_dir: layout.shared_dir(),
            rule_context,
            custom_version_id: None,
            meta_base_url: FABRIC_META_BASE_URL.to_owned(),
            bind_instance: None,
        }
    }

    /// 覆盖输出版本 ID。
    pub fn with_custom_version_id(mut self, version_id: impl Into<String>) -> Self {
        self.custom_version_id = Some(version_id.into());
        self
    }

    /// 覆盖 Meta API 基址。
    pub fn with_meta_base_url(mut self, base_url: impl Into<String>) -> Self {
        self.meta_base_url = base_url.into();
        self
    }

    /// 安装完成后绑定到指定独立实例。
    pub fn with_instance_binding(mut self, binding: InstanceBinding) -> Self {
        self.bind_instance = Some(binding);
        self
    }
}

/// Fabric 安装完成报告。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FabricInstallReport {
    /// 最终写入 `shared/versions/` 的版本 ID。
    pub version_id: String,
    /// 关联的原版 MC 版本号。
    pub mc_version: String,
    /// 已安装的 Fabric Loader 版本号。
    pub loader_version: String,
    /// 写入的 `<version_id>.json` 完整路径。
    pub version_json_path: PathBuf,
    /// 总依赖库数量。
    pub total_libraries: usize,
    /// 本次新下载的依赖库数量。
    pub downloaded_libraries: usize,
    /// 命中本地校验直接跳过的依赖库数量。
    pub skipped_libraries: usize,
    /// 若指定了 `bind_instance`，返回更新后的实例记录。
    pub instance: Option<InstanceRecord>,
}

/// Fabric Loader 安装器。
#[derive(Clone)]
pub struct FabricInstaller {
    client: reqwest::Client,
    mirror: Arc<dyn MirrorProvider>,
    downloader: Downloader,
}

impl FabricInstaller {
    /// 使用共享 HTTP 客户端、镜像源路由器与下载器配置构造 Fabric 安装器。
    pub fn new(
        client: reqwest::Client,
        mirror: Arc<dyn MirrorProvider>,
        downloader_config: DownloaderConfig,
    ) -> Result<Self> {
        let downloader = Downloader::new(client.clone(), Arc::clone(&mirror), downloader_config)?;
        Ok(Self {
            client,
            mirror,
            downloader,
        })
    }

    /// 查询兼容指定 Minecraft 版本的 Fabric Loader 列表（经镜像回退）。
    pub async fn list_loaders(
        &self,
        mc_version: &str,
        meta_base_url: Option<&str>,
        cancel: CancellationToken,
    ) -> Result<Vec<FabricLoaderEntry>> {
        validate_safe_id("minecraft version", mc_version)?;
        let base = meta_base_url
            .unwrap_or(FABRIC_META_BASE_URL)
            .trim_end_matches('/');
        let url = format!("{base}/v2/versions/loader/{mc_version}");
        let body = fetch_text_with_mirror(
            &self.client,
            self.mirror.as_ref(),
            ResourceKind::LoaderMetadata,
            &url,
            &cancel,
        )
        .await?;

        serde_json::from_str(&body).map_err(|err| CoreError::InvalidMetadata {
            detail: format!("failed to parse fabric loader list json: {err}"),
        })
    }

    /// 安装指定 MC 版本与 Fabric Loader 版本到 `shared/`，并可选绑定至目标实例。
    pub async fn install(
        &self,
        mc_version: &str,
        loader_version: &str,
        options: &FabricInstallOptions,
        cancel: CancellationToken,
        progress: Option<FabricProgressCallback>,
    ) -> Result<FabricInstallReport> {
        validate_safe_id("minecraft version", mc_version)?;
        validate_safe_id("fabric loader version", loader_version)?;
        if let Some(custom_id) = &options.custom_version_id {
            validate_safe_id("custom fabric version id", custom_id)?;
        }
        if cancel.is_cancelled() {
            return Err(CoreError::Cancelled);
        }

        emit_event(
            progress.as_ref(),
            FabricInstallEvent::FetchingProfile {
                mc_version: mc_version.to_owned(),
                loader_version: loader_version.to_owned(),
            },
        );

        let base = options.meta_base_url.trim_end_matches('/');
        let profile_url =
            format!("{base}/v2/versions/loader/{mc_version}/{loader_version}/profile/json");
        let raw_profile = fetch_text_with_mirror(
            &self.client,
            self.mirror.as_ref(),
            ResourceKind::LoaderMetadata,
            &profile_url,
            &cancel,
        )
        .await?;

        let (version_id, version_json_path, metadata) =
            write_fabric_metadata(&raw_profile, mc_version, options, progress.as_ref())?;
        let libraries_root = options.shared_dir.join("libraries");
        let resolved_libs =
            resolve_libraries(&metadata.libraries, &options.rule_context, &libraries_root)?;
        let tasks = extract_library_download_tasks(&resolved_libs);
        let total_libraries = tasks.len();
        emit_event(
            progress.as_ref(),
            FabricInstallEvent::DownloadingLibraries { total_libraries },
        );
        let outcomes = self
            .downloader
            .download_batch(tasks, cancel, wrap_download_cb(progress.as_ref()))
            .await?;
        let skipped_libraries = outcomes.iter().filter(|o| o.skipped).count();
        let downloaded_libraries = outcomes.len() - skipped_libraries;

        let instance = match &options.bind_instance {
            Some(binding) => {
                let manager = InstanceManager::new(binding.layout.clone());
                let spec = LoaderSpec::new(LoaderKind::Fabric, loader_version)
                    .with_version_id(&version_id);
                Some(manager.update_loader(&binding.instance_id, spec)?)
            }
            None => None,
        };

        emit_event(
            progress.as_ref(),
            FabricInstallEvent::Completed {
                version_id: version_id.clone(),
                total_libraries,
                downloaded_libraries,
                skipped_libraries,
            },
        );

        Ok(FabricInstallReport {
            version_id,
            mc_version: mc_version.to_owned(),
            loader_version: loader_version.to_owned(),
            version_json_path,
            total_libraries,
            downloaded_libraries,
            skipped_libraries,
            instance,
        })
    }
}

fn write_fabric_metadata(
    raw_profile: &str,
    mc_version: &str,
    options: &FabricInstallOptions,
    progress: Option<&FabricProgressCallback>,
) -> Result<(String, PathBuf, VersionMetadata)> {
    let mut metadata = VersionMetadata::from_json_str(raw_profile)?;
    let version_id = match &options.custom_version_id {
        Some(custom) => custom.clone(),
        None => {
            validate_safe_id("fabric profile id", &metadata.id)?;
            metadata.id.clone()
        }
    };
    metadata.id = version_id.clone();
    if metadata
        .inherits_from
        .as_deref()
        .is_none_or(|parent| parent.trim().is_empty())
    {
        metadata.inherits_from = Some(mc_version.to_owned());
    } else if let Some(parent) = metadata.inherits_from.as_deref() {
        validate_safe_id("fabric inheritsFrom", parent)?;
    }
    let version_json_path = options
        .shared_dir
        .join("versions")
        .join(&version_id)
        .join(format!("{version_id}.json"));
    emit_event(
        progress,
        FabricInstallEvent::WritingVersionMetadata {
            version_id: version_id.clone(),
        },
    );
    let serialized =
        serde_json::to_string_pretty(&metadata).map_err(|err| CoreError::InvalidMetadata {
            detail: format!("failed to serialize fabric version metadata: {err}"),
        })?;
    write_text_atomic(&version_json_path, &serialized)?;
    Ok((version_id, version_json_path, metadata))
}

fn emit_event(callback: Option<&FabricProgressCallback>, event: FabricInstallEvent) {
    if let Some(cb) = callback {
        cb(event);
    }
}

fn wrap_download_cb(callback: Option<&FabricProgressCallback>) -> Option<ProgressCallback> {
    callback.map(|cb| {
        let cb = Arc::clone(cb);
        Arc::new(move |event: DownloadProgressEvent| {
            cb(FabricInstallEvent::DownloadProgress(event));
        }) as ProgressCallback
    })
}

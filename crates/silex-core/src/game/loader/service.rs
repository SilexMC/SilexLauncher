//! 四大 Mod Loader（Fabric / NeoForge / Forge / OptiFine）统一门面服务。

use std::path::PathBuf;
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use tokio_util::sync::CancellationToken;

use crate::error::{CoreError, Result};
use crate::game::loader::fabric::{FabricInstallOptions, FabricInstaller};
use crate::game::loader::forge::{ForgeInstallOptions, ForgeInstaller};
use crate::game::loader::neoforge::{NeoForgeInstallOptions, NeoForgeInstaller};
use crate::game::loader::optifine::{
    OptiFineInstallOptions, OptiFineInstaller, split_optifine_version,
};
use crate::instance::{InstanceRecord, LoaderKind};
use crate::net::{DownloaderConfig, MirrorProvider};

/// 统一的 Mod Loader 可安装版本摘要。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LoaderVersionSummary {
    /// Loader 类型。
    pub kind: LoaderKind,
    /// 关联的 Minecraft 原版版本号。
    pub mc_version: String,
    /// Loader 版本号。
    pub version: String,
    /// 是否为推荐/稳定版本。
    pub recommended: bool,
    /// 是否为测试版（Beta/Alpha）。
    pub is_prerelease: bool,
    /// 附加说明（如 Forge 分支或 OptiFine 兼容 Forge 版本）。
    #[serde(default)]
    pub detail: Option<String>,
}

/// 统一 Mod Loader 安装请求。
#[derive(Debug, Clone)]
pub enum LoaderInstallRequest {
    /// 安装 Fabric Loader。
    Fabric {
        /// 目标 Minecraft 版本号。
        mc_version: String,
        /// Fabric Loader 版本号。
        loader_version: String,
        /// 安装选项。
        options: FabricInstallOptions,
    },
    /// 安装 NeoForge Loader。
    NeoForge {
        /// 目标 Minecraft 版本号。
        mc_version: String,
        /// NeoForge 版本号。
        loader_version: String,
        /// 安装选项。
        options: NeoForgeInstallOptions,
    },
    /// 安装 Minecraft Forge Loader。
    Forge {
        /// 目标 Minecraft 版本号。
        mc_version: String,
        /// Forge 版本号。
        loader_version: String,
        /// 安装选项。
        options: ForgeInstallOptions,
    },
    /// 安装 OptiFine（独立补丁模式或 Forge 共存模式）。
    OptiFine {
        /// 目标 Minecraft 版本号。
        mc_version: String,
        /// OptiFine 类型（如 `HD_U`）。
        optifine_type: String,
        /// OptiFine 补丁号（如 `I7`）。
        patch: String,
        /// 安装选项。
        options: OptiFineInstallOptions,
    },
}

/// 统一 Mod Loader 安装结果摘要。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoaderInstallOutcome {
    /// Loader 类型。
    pub kind: LoaderKind,
    /// 目标 Minecraft 版本号。
    pub mc_version: String,
    /// 已安装的 Loader 版本号。
    pub loader_version: String,
    /// 生成的 `shared/versions/` 版本 ID（OptiFine Forge 共存模式为 `None`）。
    pub version_id: Option<String>,
    /// 写入的 `<version_id>.json` 路径。
    pub version_json_path: Option<PathBuf>,
    /// OptiFine Forge 共存模式写入的 Mod JAR 路径。
    pub mod_jar_path: Option<PathBuf>,
    /// 若请求绑定了实例，返回更新后的实例记录。
    pub instance: Option<InstanceRecord>,
}

/// 四大 Mod Loader 统一门面服务。
#[derive(Clone)]
pub struct LoaderService {
    fabric: FabricInstaller,
    neoforge: NeoForgeInstaller,
    forge: ForgeInstaller,
    optifine: OptiFineInstaller,
}

impl LoaderService {
    /// 使用共享 HTTP 客户端、镜像源路由器与下载器配置构建统一门面。
    pub fn new(
        client: reqwest::Client,
        mirror: Arc<dyn MirrorProvider>,
        downloader_config: DownloaderConfig,
    ) -> Result<Self> {
        let fabric = FabricInstaller::new(
            client.clone(),
            Arc::clone(&mirror),
            downloader_config.clone(),
        )?;
        let neoforge = NeoForgeInstaller::new(
            client.clone(),
            Arc::clone(&mirror),
            downloader_config.clone(),
        )?;
        let forge = ForgeInstaller::new(
            client.clone(),
            Arc::clone(&mirror),
            downloader_config.clone(),
        )?;
        let optifine = OptiFineInstaller::new(client, mirror, downloader_config)?;
        Ok(Self {
            fabric,
            neoforge,
            forge,
            optifine,
        })
    }

    /// 返回底层 Fabric 安装器引用。
    pub fn fabric(&self) -> &FabricInstaller {
        &self.fabric
    }

    /// 返回底层 NeoForge 安装器引用。
    pub fn neoforge(&self) -> &NeoForgeInstaller {
        &self.neoforge
    }

    /// 返回底层 Forge 安装器引用。
    pub fn forge(&self) -> &ForgeInstaller {
        &self.forge
    }

    /// 返回底层 OptiFine 安装器引用。
    pub fn optifine(&self) -> &OptiFineInstaller {
        &self.optifine
    }

    /// 查询指定 Loader 类型在目标 Minecraft 版本下的可安装版本列表。
    pub async fn list_versions(
        &self,
        kind: LoaderKind,
        mc_version: &str,
        cancel: CancellationToken,
    ) -> Result<Vec<LoaderVersionSummary>> {
        match kind {
            LoaderKind::Vanilla => Err(CoreError::InvalidConfig {
                detail: "vanilla does not support mod loader version listing".to_owned(),
            }),
            LoaderKind::Fabric => {
                let entries = self.fabric.list_loaders(mc_version, None, cancel).await?;
                Ok(entries
                    .into_iter()
                    .map(|e| LoaderVersionSummary {
                        kind: LoaderKind::Fabric,
                        mc_version: mc_version.to_owned(),
                        version: e.loader.version,
                        recommended: e.loader.stable,
                        is_prerelease: !e.loader.stable,
                        detail: Some(format!("intermediary {}", e.intermediary.version)),
                    })
                    .collect())
            }
            LoaderKind::NeoForge => {
                let entries = self
                    .neoforge
                    .list_versions(mc_version, None, None, cancel)
                    .await?;
                Ok(entries
                    .into_iter()
                    .map(|e| LoaderVersionSummary {
                        kind: LoaderKind::NeoForge,
                        mc_version: e.mc_version,
                        version: e.version,
                        recommended: !e.is_beta,
                        is_prerelease: e.is_beta,
                        detail: if e.is_legacy_forge {
                            Some("1.20.1 legacy".to_owned())
                        } else {
                            None
                        },
                    })
                    .collect())
            }
            LoaderKind::Forge => {
                let entries = self
                    .forge
                    .list_versions(mc_version, None, None, cancel)
                    .await?;
                Ok(entries
                    .into_iter()
                    .map(|e| LoaderVersionSummary {
                        kind: LoaderKind::Forge,
                        mc_version: e.mc_version,
                        version: e.version,
                        recommended: false,
                        is_prerelease: false,
                        detail: e.branch.or(e.modified),
                    })
                    .collect())
            }
            LoaderKind::OptiFine => {
                let entries = self
                    .optifine
                    .list_versions(mc_version, None, cancel)
                    .await?;
                Ok(entries
                    .into_iter()
                    .map(|e| {
                        let version = e.display_version();
                        let detail = e.forge.map(|f| format!("forge {f}"));
                        LoaderVersionSummary {
                            kind: LoaderKind::OptiFine,
                            mc_version: e.mc_version,
                            version,
                            recommended: false,
                            is_prerelease: false,
                            detail,
                        }
                    })
                    .collect())
            }
        }
    }

    /// 执行统一 Mod Loader 安装请求。
    pub async fn install(
        &self,
        request: LoaderInstallRequest,
        cancel: CancellationToken,
    ) -> Result<LoaderInstallOutcome> {
        match request {
            LoaderInstallRequest::Fabric {
                mc_version,
                loader_version,
                options,
            } => {
                let r = self
                    .fabric
                    .install(&mc_version, &loader_version, &options, cancel, None)
                    .await?;
                Ok(LoaderInstallOutcome {
                    kind: LoaderKind::Fabric,
                    mc_version: r.mc_version,
                    loader_version: r.loader_version,
                    version_id: Some(r.version_id),
                    version_json_path: Some(r.version_json_path),
                    mod_jar_path: None,
                    instance: r.instance,
                })
            }
            LoaderInstallRequest::NeoForge {
                mc_version,
                loader_version,
                options,
            } => {
                let r = self
                    .neoforge
                    .install(&mc_version, &loader_version, &options, cancel, None)
                    .await?;
                Ok(LoaderInstallOutcome {
                    kind: LoaderKind::NeoForge,
                    mc_version: r.mc_version,
                    loader_version: r.loader_version,
                    version_id: Some(r.version_id),
                    version_json_path: Some(r.version_json_path),
                    mod_jar_path: None,
                    instance: r.instance,
                })
            }
            LoaderInstallRequest::Forge {
                mc_version,
                loader_version,
                options,
            } => {
                let r = self
                    .forge
                    .install(&mc_version, &loader_version, &options, cancel, None)
                    .await?;
                Ok(LoaderInstallOutcome {
                    kind: LoaderKind::Forge,
                    mc_version: r.mc_version,
                    loader_version: r.loader_version,
                    version_id: Some(r.version_id),
                    version_json_path: Some(r.version_json_path),
                    mod_jar_path: None,
                    instance: r.instance,
                })
            }
            LoaderInstallRequest::OptiFine {
                mc_version,
                optifine_type,
                patch,
                options,
            } => {
                let r = self
                    .optifine
                    .install(&mc_version, &optifine_type, &patch, &options, cancel, None)
                    .await?;
                Ok(LoaderInstallOutcome {
                    kind: LoaderKind::OptiFine,
                    mc_version: r.mc_version,
                    loader_version: format!("{}_{}", r.optifine_type, r.patch),
                    version_id: r.version_id,
                    version_json_path: r.version_json_path,
                    mod_jar_path: r.mod_jar_path,
                    instance: r.instance,
                })
            }
        }
    }

    /// 辅助解析 OptiFine 版本字符串（供上层 CLI / UI 便捷调用）。
    pub fn parse_optifine_version(raw: &str) -> Result<(String, String)> {
        split_optifine_version(raw)
    }
}

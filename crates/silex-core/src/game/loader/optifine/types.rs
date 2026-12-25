//! OptiFine 版本条目、安装模式、选项、报告模型与列表解析规则。

use std::path::PathBuf;
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::error::{CoreError, Result};
use crate::game::launch::sanitizer::LogSanitizer;
use crate::game::loader::InstanceBinding;
use crate::instance::InstanceRecord;
use crate::minecraft::RuleContext;
use crate::net::DownloadProgressEvent;
use crate::platform::config::StorageLayout;

/// OptiFine 默认镜像列表与下载基址（BMCLAPI）。
pub const OPTIFINE_BMCLAPI_BASE_URL: &str = "https://bmclapi2.bangbang93.com";

/// 经典 LaunchWrapper 版本号（当 OptiFine 包内无 `launchwrapper-of.txt` 或等于 `1.12` 时使用）。
pub const LAUNCHWRAPPER_LEGACY_VERSION: &str = "1.12";

/// 经典 LaunchWrapper Maven 坐标。
pub const LAUNCHWRAPPER_LEGACY_COORD: &str = "net.minecraft:launchwrapper:1.12";

/// 经典 LaunchWrapper 远程下载相对路径。
pub(super) const LAUNCHWRAPPER_LEGACY_REL_PATH: &str =
    "net/minecraft/launchwrapper/1.12/launchwrapper-1.12.jar";

/// OptiFine 可安装版本条目。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OptiFineVersionEntry {
    /// 目标 Minecraft 版本号。
    pub mc_version: String,
    /// OptiFine 类型（如 `HD_U`）。
    #[serde(rename = "type")]
    pub optifine_type: String,
    /// OptiFine 补丁号（如 `I7`、`G9`）。
    pub patch: String,
    /// 原始安装包文件名。
    pub filename: String,
    /// 推荐搭配的 Forge 版本（若有）。
    #[serde(default)]
    pub forge: Option<String>,
    /// 安装包下载地址。
    pub download_url: String,
}

impl OptiFineVersionEntry {
    /// 返回面向展示与 CLI 传参的组合版本号（`<type>_<patch>`）。
    pub fn display_version(&self) -> String {
        format!("{}_{}", self.optifine_type, self.patch)
    }
}

/// OptiFine 安装模式。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OptiFineInstallMode {
    /// 独立安装模式：执行 `optifine.Patcher` 并生成继承 `version.json`。
    Standalone {
        /// 已匹配目标 MC 版本的 Java 可执行文件路径。
        java_executable: PathBuf,
    },
    /// Forge 共存模式：仅将 OptiFine 安装包下载至指定 `mods/` 目录（不覆盖实例 Forge 绑定）。
    ForgeMod {
        /// 目标实例 `mods/` 目录路径。
        mods_dir: PathBuf,
    },
}

/// OptiFine 安装阶段事件。
#[derive(Debug, Clone)]
pub enum OptiFineInstallEvent {
    /// 正在下载 OptiFine 安装包。
    DownloadingPackage {
        /// 目标版本标识（`<type>_<patch>`）。
        version: String,
    },
    /// 正在准备 LaunchWrapper 依赖（内嵌提取或远程下载）。
    PreparingLaunchWrapper {
        /// LaunchWrapper Maven 坐标。
        coord: String,
    },
    /// 正在执行 `optifine.Patcher` 生成补丁库。
    RunningPatcher,
    /// 正在写入继承版 `version.json`。
    WritingVersionMetadata {
        /// 最终版本 ID。
        version_id: String,
    },
    /// 底层单文件下载进度透传。
    DownloadProgress(DownloadProgressEvent),
    /// 安装完成。
    Completed {
        /// 独立模式生成的版本 ID。
        version_id: Option<String>,
        /// Forge 共存模式写入的 Mod JAR 路径。
        mod_jar_path: Option<PathBuf>,
    },
}

/// OptiFine 安装进度回调类型。
pub type OptiFineProgressCallback = Arc<dyn Fn(OptiFineInstallEvent) + Send + Sync>;

/// OptiFine 安装选项。
#[derive(Debug, Clone)]
pub struct OptiFineInstallOptions {
    /// 方案 A 共享资产目录（`<silex_root>/shared`）。
    pub shared_dir: PathBuf,
    /// 安装模式（独立补丁模式或 Forge 共存模组模式）。
    pub mode: OptiFineInstallMode,
    /// 规则评估上下文。
    pub rule_context: RuleContext,
    /// 独立模式可选自定义输出版本 ID。
    pub custom_version_id: Option<String>,
    /// OptiFine 镜像 API 基址（默认 [`OPTIFINE_BMCLAPI_BASE_URL`]）。
    pub api_base_url: String,
    /// 经典 LaunchWrapper 1.12 仓库基址（默认 `https://libraries.minecraft.net`）。
    pub libraries_base_url: String,
    /// 可选：独立模式安装完成后自动绑定至指定独立实例。
    pub bind_instance: Option<InstanceBinding>,
    /// 可选脱敏器（透传至 Patcher 日志）。
    pub sanitizer: LogSanitizer,
}

impl OptiFineInstallOptions {
    /// 基于方案 A [`StorageLayout`] 构造默认 OptiFine 安装选项。
    pub fn for_storage(
        layout: &StorageLayout,
        mode: OptiFineInstallMode,
        rule_context: RuleContext,
    ) -> Self {
        Self {
            shared_dir: layout.shared_dir(),
            mode,
            rule_context,
            custom_version_id: None,
            api_base_url: OPTIFINE_BMCLAPI_BASE_URL.to_owned(),
            libraries_base_url: crate::minecraft::libraries::MOJANG_LIBRARIES_BASE_URL.to_owned(),
            bind_instance: None,
            sanitizer: LogSanitizer::new(),
        }
    }

    /// 覆盖独立模式输出版本 ID。
    pub fn with_custom_version_id(mut self, version_id: impl Into<String>) -> Self {
        self.custom_version_id = Some(version_id.into());
        self
    }

    /// 覆盖 OptiFine API/下载基址。
    pub fn with_api_base_url(mut self, base_url: impl Into<String>) -> Self {
        self.api_base_url = base_url.into();
        self
    }

    /// 覆盖 LaunchWrapper 仓库基址。
    pub fn with_libraries_base_url(mut self, base_url: impl Into<String>) -> Self {
        self.libraries_base_url = base_url.into();
        self
    }

    /// 独立模式安装完成后绑定至指定独立实例。
    pub fn with_instance_binding(mut self, binding: InstanceBinding) -> Self {
        self.bind_instance = Some(binding);
        self
    }
}

/// OptiFine 安装完成报告。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OptiFineInstallReport {
    /// 目标 Minecraft 原版版本号。
    pub mc_version: String,
    /// OptiFine 类型。
    pub optifine_type: String,
    /// OptiFine 补丁号。
    pub patch: String,
    /// 独立模式生成的版本 ID（Forge 共存模式为 `None`）。
    pub version_id: Option<String>,
    /// 独立模式写入的 `<version_id>.json` 路径。
    pub version_json_path: Option<PathBuf>,
    /// 独立模式由 Patcher 生成的库文件路径。
    pub patched_library_path: Option<PathBuf>,
    /// Forge 共存模式下载至 `mods/` 的 JAR 路径。
    pub mod_jar_path: Option<PathBuf>,
    /// 独立模式使用的 LaunchWrapper Maven 坐标。
    pub launchwrapper_coord: Option<String>,
    /// 若指定了 `bind_instance` 且为独立模式，返回更新后的实例记录。
    pub instance: Option<InstanceRecord>,
}

/// 解析 BMCLAPI `/optifine/<mc_version>` 返回的版本列表并按 `patch` 降序排列。
pub fn parse_optifine_version_list(
    mc_version: &str,
    body: &str,
    api_base_url: &str,
) -> Result<Vec<OptiFineVersionEntry>> {
    #[derive(Deserialize)]
    struct RawEntry {
        #[serde(rename = "type")]
        optifine_type: String,
        patch: String,
        #[serde(default)]
        filename: String,
        #[serde(default)]
        forge: Option<String>,
    }

    let base = api_base_url.trim_end_matches('/');
    let raw_entries: Vec<RawEntry> =
        serde_json::from_str(body).map_err(|err| CoreError::InvalidMetadata {
            detail: format!("failed to parse optifine version list json: {err}"),
        })?;

    let mut entries: Vec<OptiFineVersionEntry> = raw_entries
        .into_iter()
        .filter_map(|raw| {
            let optifine_type = raw.optifine_type.trim();
            let patch = raw.patch.trim();
            if optifine_type.is_empty() || patch.is_empty() {
                return None;
            }
            let filename = if raw.filename.trim().is_empty() {
                format!("OptiFine_{mc_version}_{optifine_type}_{patch}.jar")
            } else {
                raw.filename.trim().to_owned()
            };
            let download_url = format!("{base}/optifine/{mc_version}/{optifine_type}/{patch}");
            Some(OptiFineVersionEntry {
                mc_version: mc_version.to_owned(),
                optifine_type: optifine_type.to_owned(),
                patch: patch.to_owned(),
                filename,
                forge: raw.forge.filter(|s| !s.trim().is_empty()),
                download_url,
            })
        })
        .collect();
    entries.sort_by(|a, b| b.patch.cmp(&a.patch));
    Ok(entries)
}

/// 将 `HD_U_I7` 形式的版本字符串拆分为 `(optifine_type, patch)`（如 `("HD_U", "I7")`）。
pub fn split_optifine_version(raw: &str) -> Result<(String, String)> {
    let trimmed = raw.trim();
    let Some((optifine_type, patch)) = trimmed.rsplit_once('_') else {
        return Err(CoreError::InvalidConfig {
            detail: format!("optifine version must look like '<type>_<patch>', got '{raw}'"),
        });
    };
    if optifine_type.trim().is_empty() || patch.trim().is_empty() {
        return Err(CoreError::InvalidConfig {
            detail: format!("invalid optifine version '{raw}'"),
        });
    }
    Ok((optifine_type.to_owned(), patch.to_owned()))
}

//! Forge 版本条目、安装选项、事件与报告模型及列表解析规则。

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::error::{CoreError, Result};
use crate::game::launch::sanitizer::LogSanitizer;
use crate::game::loader::InstanceBinding;
use crate::game::loader::processor::{ProcessorEvent, ProcessorExecutionReport};
use crate::game::minecraft::RuleContext;
use crate::instance::InstanceRecord;
use crate::platform::config::StorageLayout;
use crate::platform::net::DownloadProgressEvent;

/// Forge 官方全量版本元数据地址（配合 `#<mc_version>` 供镜像源精确路由至 BMCLAPI）。
pub const FORGE_METADATA_URL: &str =
    "https://files.minecraftforge.net/net/minecraftforge/forge/maven-metadata.json";

/// Forge 官方 Maven 仓库基址。
pub const FORGE_MAVEN_BASE_URL: &str = "https://maven.minecraftforge.net";

/// Forge 安装协议模式。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ForgeInstallMode {
    /// 现代 Forge（1.13+）：依赖 `install_profile.json` + `version.json` 与受控 Processor。
    Modern,
    /// 经典老版 Forge（1.12.2 及以下）：依赖 `install` + `versionInfo` 与 universal jar 提取。
    Legacy,
}

/// Forge 可安装版本条目。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ForgeVersionEntry {
    /// 目标 Minecraft 版本号。
    pub mc_version: String,
    /// 面向展示与绑定的 Forge 版本号（如 `47.3.0`）。
    pub version: String,
    /// Maven 坐标中的完整版本号（如 `1.20.1-47.3.0` 或 `1.8.9-11.15.1.2318-1.8.9`）。
    pub raw_version: String,
    /// 可选分支标识（老版部分版本带如 `1.8.9` / `1.7.10` 等分支后缀）。
    #[serde(default)]
    pub branch: Option<String>,
    /// 构建号（BMCLAPI 返回时填充）。
    #[serde(default)]
    pub build: Option<u64>,
    /// 构建更新时间（BMCLAPI 返回时填充）。
    #[serde(default)]
    pub modified: Option<String>,
    /// 安装器 JAR 下载地址。
    pub installer_url: String,
}

/// Forge 安装阶段事件。
#[derive(Debug, Clone)]
pub enum ForgeInstallEvent {
    /// 正在下载 Forge 安装器 JAR。
    DownloadingInstaller {
        /// 目标 Forge 版本号。
        version: String,
    },
    /// 正在解析安装器并解压预置文件。
    ExtractingInstaller {
        /// 识别到的安装协议模式。
        mode: ForgeInstallMode,
        /// 解压出的文件数量。
        extracted_files: usize,
    },
    /// 正在并发下载缺失的依赖库。
    DownloadingLibraries {
        /// 下载任务总数。
        total_libraries: usize,
    },
    /// 底层单文件下载进度透传。
    DownloadProgress(DownloadProgressEvent),
    /// 后处理器执行阶段事件透传（仅现代模式触发）。
    Processor(ProcessorEvent),
    /// 正在写入版本元数据 JSON 到 `shared/versions/`。
    WritingVersionMetadata {
        /// 最终生成或覆盖的版本 ID。
        version_id: String,
    },
    /// 安装完成。
    Completed {
        /// 最终版本 ID。
        version_id: String,
        /// 实际使用的安装模式。
        mode: ForgeInstallMode,
        /// 处理器执行报告（老版模式全为 0）。
        processor_report: ProcessorExecutionReport,
    },
}

/// Forge 安装进度回调类型。
pub type ForgeProgressCallback = Arc<dyn Fn(ForgeInstallEvent) + Send + Sync>;

/// Forge 安装选项。
#[derive(Debug, Clone)]
pub struct ForgeInstallOptions {
    /// 方案 A 共享资产目录（`<silex_root>/shared`）。
    pub shared_dir: PathBuf,
    /// 已匹配目标 MC 版本的 Java 可执行文件路径（现代模式执行 Processor 必需）。
    pub java_executable: PathBuf,
    /// 规则评估上下文。
    pub rule_context: RuleContext,
    /// 可选自定义输出版本 ID。
    pub custom_version_id: Option<String>,
    /// 可选老版 Forge 分支后缀（拼装 `forge-{mc}-{ver}-{branch}-installer.jar`）。
    pub branch: Option<String>,
    /// 官方 Maven 仓库基址（默认 [`FORGE_MAVEN_BASE_URL`]）。
    pub maven_base_url: String,
    /// 可选：安装完成后自动绑定至指定独立实例。
    pub bind_instance: Option<InstanceBinding>,
    /// 可选脱敏器（透传至处理器日志）。
    pub sanitizer: LogSanitizer,
}

impl ForgeInstallOptions {
    /// 基于方案 A [`StorageLayout`] 构造默认 Forge 安装选项。
    pub fn for_storage(
        layout: &StorageLayout,
        java_executable: impl Into<PathBuf>,
        rule_context: RuleContext,
    ) -> Self {
        Self {
            shared_dir: layout.shared_dir(),
            java_executable: java_executable.into(),
            rule_context,
            custom_version_id: None,
            branch: None,
            maven_base_url: FORGE_MAVEN_BASE_URL.to_owned(),
            bind_instance: None,
            sanitizer: LogSanitizer::new(),
        }
    }

    /// 覆盖输出版本 ID。
    pub fn with_custom_version_id(mut self, version_id: impl Into<String>) -> Self {
        self.custom_version_id = Some(version_id.into());
        self
    }

    /// 指定 Forge 分支后缀（老版特殊构建需要）。
    pub fn with_branch(mut self, branch: impl Into<String>) -> Self {
        let raw = branch.into();
        let trimmed = raw.trim();
        if !trimmed.is_empty() {
            self.branch = Some(trimmed.to_owned());
        }
        self
    }

    /// 覆盖 Maven 仓库基址。
    pub fn with_maven_base_url(mut self, base_url: impl Into<String>) -> Self {
        self.maven_base_url = base_url.into();
        self
    }

    /// 安装完成后绑定至指定独立实例。
    pub fn with_instance_binding(mut self, binding: InstanceBinding) -> Self {
        self.bind_instance = Some(binding);
        self
    }
}

/// Forge 安装完成报告。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ForgeInstallReport {
    /// 最终版本 ID。
    pub version_id: String,
    /// 目标原版 MC 版本号。
    pub mc_version: String,
    /// Forge 版本号。
    pub loader_version: String,
    /// 实际使用的安装模式（现代或老版）。
    pub mode: ForgeInstallMode,
    /// 写入的 `<version_id>.json` 路径。
    pub version_json_path: PathBuf,
    /// 从安装器内解压出的预置文件数（universal jar 或 `maven/` 文件）。
    pub extracted_files: usize,
    /// 下载任务总数。
    pub total_libraries: usize,
    /// 本次新下载的依赖库数。
    pub downloaded_libraries: usize,
    /// 命中校验跳过的依赖库数。
    pub skipped_libraries: usize,
    /// 处理器执行报告（老版模式全为 0）。
    pub processor_report: ProcessorExecutionReport,
    /// 若指定了 `bind_instance`，返回更新后的实例记录。
    pub instance: Option<InstanceRecord>,
}

/// 同时兼容 BMCLAPI JSON 数组与官方 `maven-metadata.json` 对象格式的 Forge 版本列表解析器。
pub fn parse_forge_version_list(
    mc_version: &str,
    body: &str,
    maven_base_url: &str,
) -> Result<Vec<ForgeVersionEntry>> {
    let maven_base = maven_base_url.trim_end_matches('/');
    let trimmed = body.trim_start();
    if trimmed.starts_with('[') {
        #[derive(Deserialize)]
        struct BmclForgeEntry {
            #[serde(default)]
            build: Option<u64>,
            version: String,
            #[serde(default)]
            branch: Option<String>,
            #[serde(default)]
            modified: Option<String>,
        }
        let mut items: Vec<BmclForgeEntry> =
            serde_json::from_str(body).map_err(|err| CoreError::InvalidMetadata {
                detail: format!("failed to parse bmclapi forge version list json: {err}"),
            })?;
        items.sort_by_key(|a| std::cmp::Reverse(a.build));

        return Ok(items
            .into_iter()
            .filter_map(|item| {
                let ver = item.version.trim();
                if ver.is_empty() {
                    return None;
                }
                let branch = item
                    .branch
                    .as_deref()
                    .map(str::trim)
                    .filter(|b| !b.is_empty())
                    .map(str::to_owned);
                let full = match branch.as_deref() {
                    Some(b) => format!("{mc_version}-{ver}-{b}"),
                    None => format!("{mc_version}-{ver}"),
                };
                let installer_url = format!(
                    "{maven_base}/net/minecraftforge/forge/{full}/forge-{full}-installer.jar"
                );
                Some(ForgeVersionEntry {
                    mc_version: mc_version.to_owned(),
                    version: ver.to_owned(),
                    raw_version: full,
                    branch,
                    build: item.build,
                    modified: item.modified,
                    installer_url,
                })
            })
            .collect());
    }

    let meta_map: BTreeMap<String, Vec<String>> =
        serde_json::from_str(body).map_err(|err| CoreError::InvalidMetadata {
            detail: format!("failed to parse official forge maven-metadata.json: {err}"),
        })?;
    let Some(raw_versions) = meta_map.get(mc_version) else {
        return Ok(Vec::new());
    };

    let prefix = format!("{mc_version}-");
    let mut entries = Vec::with_capacity(raw_versions.len());
    for raw in raw_versions.iter().rev() {
        let rest = raw.strip_prefix(&prefix).unwrap_or(raw);
        let (version, branch) = match rest.split_once('-') {
            Some((ver, br)) if !br.is_empty() => (ver.to_owned(), Some(br.to_owned())),
            _ => (rest.to_owned(), None),
        };
        if version.is_empty() {
            continue;
        }
        let installer_url =
            format!("{maven_base}/net/minecraftforge/forge/{raw}/forge-{raw}-installer.jar");
        entries.push(ForgeVersionEntry {
            mc_version: mc_version.to_owned(),
            version,
            raw_version: raw.clone(),
            branch,
            build: None,
            modified: None,
            installer_url,
        });
    }
    Ok(entries)
}

/// 构造 Forge 安装器 JAR 的官方 Maven 下载地址。
pub fn build_forge_installer_url(
    mc_version: &str,
    forge_version: &str,
    branch: Option<&str>,
    maven_base_url: &str,
) -> String {
    let maven_base = maven_base_url.trim_end_matches('/');
    let prefix = format!("{mc_version}-");
    let full = if forge_version.starts_with(&prefix) {
        match branch.map(str::trim).filter(|b| !b.is_empty()) {
            Some(b) if !forge_version.ends_with(&format!("-{b}")) => {
                format!("{forge_version}-{b}")
            }
            _ => forge_version.to_owned(),
        }
    } else {
        match branch.map(str::trim).filter(|b| !b.is_empty()) {
            Some(b) => format!("{mc_version}-{forge_version}-{b}"),
            None => format!("{mc_version}-{forge_version}"),
        }
    };
    format!("{maven_base}/net/minecraftforge/forge/{full}/forge-{full}-installer.jar")
}

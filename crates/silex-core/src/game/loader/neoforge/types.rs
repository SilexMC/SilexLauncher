//! NeoForge 版本条目、安装选项、事件与报告模型及版本筛选规则。

use std::path::PathBuf;
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::game::launch::sanitizer::LogSanitizer;
use crate::game::loader::InstanceBinding;
use crate::game::loader::processor::{ProcessorEvent, ProcessorExecutionReport};
use crate::game::minecraft::RuleContext;
use crate::instance::InstanceRecord;
use crate::platform::config::StorageLayout;
use crate::platform::net::DownloadProgressEvent;

/// NeoForge 官方版本元数据 API 基址。
pub const NEOFORGE_API_BASE_URL: &str = "https://maven.neoforged.net/api/maven/versions/releases";
/// NeoForge 官方 Maven 仓库基址。
pub const NEOFORGE_MAVEN_BASE_URL: &str = "https://maven.neoforged.net/releases";

/// 已知损坏且不可下载的 1.20.1 NeoForge 过渡版本。
pub(super) const BROKEN_LEGACY_VERSION: &str = "47.1.82";

/// NeoForge 可安装版本条目。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NeoForgeVersionEntry {
    /// 目标 Minecraft 版本号。
    pub mc_version: String,
    /// 面向展示与绑定的 NeoForge 版本号。
    pub version: String,
    /// Maven 坐标中的原始版本号（如 1.20.1 过渡版可能带 `1.20.1-` 前缀）。
    pub raw_version: String,
    /// 是否属于 1.20.1 过渡期 `net/neoforged/forge` 包。
    pub is_legacy_forge: bool,
    /// 是否为测试版（含 `beta` / `alpha`）。
    pub is_beta: bool,
    /// 官方安装器 JAR 下载地址。
    pub installer_url: String,
}

/// NeoForge 安装阶段事件。
#[derive(Debug, Clone)]
pub enum NeoForgeInstallEvent {
    /// 正在下载安装器 JAR。
    DownloadingInstaller {
        /// 目标 NeoForge 版本号。
        version: String,
    },
    /// 正在解析安装器并解压内嵌 Maven 依赖。
    ExtractingInstaller {
        /// 解压出的预置文件数。
        extracted_files: usize,
    },
    /// 正在并发下载安装器与版本依赖库。
    DownloadingLibraries {
        /// 下载任务总数。
        total_libraries: usize,
    },
    /// 底层单文件下载进度透传。
    DownloadProgress(DownloadProgressEvent),
    /// 后处理器执行阶段事件透传。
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
        /// 处理器执行报告。
        processor_report: ProcessorExecutionReport,
    },
}

/// NeoForge 安装进度回调类型。
pub type NeoForgeProgressCallback = Arc<dyn Fn(NeoForgeInstallEvent) + Send + Sync>;

/// NeoForge 安装选项。
#[derive(Debug, Clone)]
pub struct NeoForgeInstallOptions {
    /// 方案 A 共享资产目录（`<silex_root>/shared`）。
    pub shared_dir: PathBuf,
    /// 已匹配目标 MC 版本的 Java 可执行文件路径（用于执行 Processor）。
    pub java_executable: PathBuf,
    /// 规则评估上下文。
    pub rule_context: RuleContext,
    /// 可选自定义输出版本 ID。
    pub custom_version_id: Option<String>,
    /// 官方 Maven 仓库基址（默认 [`NEOFORGE_MAVEN_BASE_URL`]）。
    pub maven_base_url: String,
    /// 可选：安装完成后自动绑定至指定独立实例。
    pub bind_instance: Option<InstanceBinding>,
    /// 可选脱敏器（透传至处理器日志）。
    pub sanitizer: LogSanitizer,
}

impl NeoForgeInstallOptions {
    /// 基于方案 A [`StorageLayout`] 构造默认 NeoForge 安装选项。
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
            maven_base_url: NEOFORGE_MAVEN_BASE_URL.to_owned(),
            bind_instance: None,
            sanitizer: LogSanitizer::new(),
        }
    }

    /// 覆盖输出版本 ID。
    pub fn with_custom_version_id(mut self, version_id: impl Into<String>) -> Self {
        self.custom_version_id = Some(version_id.into());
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

/// NeoForge 安装完成报告。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NeoForgeInstallReport {
    /// 最终版本 ID。
    pub version_id: String,
    /// 目标原版 MC 版本号。
    pub mc_version: String,
    /// NeoForge 版本号。
    pub loader_version: String,
    /// 写入的 `<version_id>.json` 路径。
    pub version_json_path: PathBuf,
    /// 从安装器内嵌 `maven/` 解压出的文件数。
    pub extracted_maven_files: usize,
    /// 下载任务总数。
    pub total_libraries: usize,
    /// 本次新下载的依赖库数。
    pub downloaded_libraries: usize,
    /// 命中校验跳过的依赖库数。
    pub skipped_libraries: usize,
    /// 处理器执行报告。
    pub processor_report: ProcessorExecutionReport,
    /// 若指定了 `bind_instance`，返回更新后的实例记录。
    pub instance: Option<InstanceRecord>,
}

/// 根据目标 MC 版本筛选 NeoForge 版本列表并逆序排列（最新在前）。
pub fn filter_neoforge_versions(
    mc_version: &str,
    raw_versions: &[String],
    maven_base_url: &str,
) -> Vec<NeoForgeVersionEntry> {
    let is_legacy = mc_version == "1.20.1";
    let prefix = if is_legacy {
        None
    } else {
        neoforge_version_prefix(mc_version)
    };
    let maven_base = maven_base_url.trim_end_matches('/');

    let mut entries: Vec<NeoForgeVersionEntry> = raw_versions
        .iter()
        .filter_map(|raw| {
            if is_legacy {
                let display = raw.strip_prefix("1.20.1-").unwrap_or(raw);
                if display == BROKEN_LEGACY_VERSION {
                    return None;
                }
                let url =
                    format!("{maven_base}/net/neoforged/forge/{raw}/forge-{raw}-installer.jar");
                Some(NeoForgeVersionEntry {
                    mc_version: mc_version.to_owned(),
                    version: display.to_owned(),
                    raw_version: raw.clone(),
                    is_legacy_forge: true,
                    is_beta: is_prerelease(display),
                    installer_url: url,
                })
            } else {
                let required_prefix = prefix.as_deref()?;
                if !raw.starts_with(required_prefix) {
                    return None;
                }
                let url = format!(
                    "{maven_base}/net/neoforged/neoforge/{raw}/neoforge-{raw}-installer.jar"
                );
                Some(NeoForgeVersionEntry {
                    mc_version: mc_version.to_owned(),
                    version: raw.clone(),
                    raw_version: raw.clone(),
                    is_legacy_forge: false,
                    is_beta: is_prerelease(raw),
                    installer_url: url,
                })
            }
        })
        .collect();
    entries.reverse();
    entries
}

/// 将 Minecraft 版本号映射为 NeoForge 版本前缀。
///
/// - 旧版 `1.<minor>[.<patch>]`（如 `1.21`、`1.21.4`）映射为 `<minor>.<patch>.`（如 `21.0.`、`21.4.`）。
/// - 年份版 `<year>.<drop>[.<hotfix>]`（如 `26.4`、`26.4.1`）映射为 `<year>.<drop>.<hotfix>.`（如 `26.4.0.`、`26.4.1.`）。
pub fn neoforge_version_prefix(mc_version: &str) -> Option<String> {
    let mut parts = mc_version.split('.');
    let major = parse_ascii_u32(parts.next()?)?;
    if major == 1 {
        let minor = parse_ascii_u32(parts.next()?)?;
        let patch = match parts.next() {
            Some(patch_str) => parse_ascii_u32(patch_str)?,
            None => 0,
        };
        if parts.next().is_some() {
            return None;
        }
        Some(format!("{minor}.{patch}."))
    } else if major >= 26 {
        let drop = parse_ascii_u32(parts.next()?)?;
        let hotfix = match parts.next() {
            Some(hotfix_str) => parse_ascii_u32(hotfix_str)?,
            None => 0,
        };
        if parts.next().is_some() {
            return None;
        }
        Some(format!("{major}.{drop}.{hotfix}."))
    } else {
        None
    }
}

fn parse_ascii_u32(segment: &str) -> Option<u32> {
    if segment.is_empty() || !segment.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    segment.parse().ok()
}

pub(super) fn build_installer_url(mc_version: &str, version: &str, maven_base: &str) -> String {
    if mc_version == "1.20.1" {
        let raw_version = if version.starts_with("1.20.1-") {
            version.to_owned()
        } else {
            format!("1.20.1-{version}")
        };
        format!("{maven_base}/net/neoforged/forge/{raw_version}/forge-{raw_version}-installer.jar")
    } else {
        format!("{maven_base}/net/neoforged/neoforge/{version}/neoforge-{version}-installer.jar")
    }
}

fn is_prerelease(version: &str) -> bool {
    let lower = version.to_ascii_lowercase();
    lower.contains("beta") || lower.contains("alpha")
}

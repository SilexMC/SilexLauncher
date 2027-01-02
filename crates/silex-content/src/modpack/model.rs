//! `.mrpack` 整合包格式模型、依赖映射与导入导出选项定义。

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use silex_core::instance::{InstanceRecord, LoaderKind, LoaderSpec};
use silex_core::minecraft::InstallOptions;
use silex_core::net::{DownloaderConfig, MirrorProvider};

use crate::error::{ContentError, Result};

/// `.mrpack` 根清单 `modrinth.index.json` 标准文件名。
pub(crate) const MRPACK_INDEX_FILE_NAME: &str = "modrinth.index.json";

/// Silex 原生整合包根清单 `silex.pack.json` 标准文件名。
pub(crate) const SILEX_PACK_MANIFEST_FILE_NAME: &str = "silex.pack.json";

/// 整合包导出格式。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ExportFormat {
    /// Silex 一等公民整合包（`.zip`，兼容标准清单并支持内置启动器与扩展元数据）。
    #[default]
    SilexZip,
    /// 标准 Modrinth 整合包（`.mrpack`）。
    Mrpack,
}

impl ExportFormat {
    /// 返回当前导出格式对应的标准文件扩展名（不含点号）。
    pub fn extension(self) -> &'static str {
        match self {
            Self::SilexZip => "zip",
            Self::Mrpack => "mrpack",
        }
    }
}

/// Silex 一等公民整合包扩展清单（`silex.pack.json`）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SilexPackManifest {
    /// Silex 清单格式版本（当前为 `1`）。
    pub(crate) format_version: u32,
    /// 整合包显示名称。
    pub(crate) name: String,
    /// 整合包版本号。
    pub(crate) version_id: String,
    /// 可选整合包简介。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) summary: Option<String>,
    /// 目标 Minecraft 原版版本号。
    pub(crate) mc_version: String,
    /// 目标 Mod Loader 规格。
    pub(crate) loader: LoaderSpec,
    /// 若内置了启动器单份可执行文件，则记录其在压缩包根目录下的文件名。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) bundled_launcher: Option<String>,
    /// 是否包含 TaCZ 枪包目录（`tacz/`）。
    #[serde(default)]
    pub(crate) includes_tacz: bool,
}

/// 默认允许从 `overrides/` 与 `client-overrides/` 累计解压的最大字节数（512 MiB）。
pub(crate) const DEFAULT_MAX_OVERRIDE_BYTES: u64 = 512 * 1024 * 1024;

/// 默认整合包文件并发下载上限。
pub(crate) const DEFAULT_MRPACK_CONCURRENCY: usize = 8;

/// `modrinth.index.json` 完整清单结构。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct MrpackIndex {
    /// 格式版本（当前标准恒为 `1`）。
    pub(crate) format_version: u32,
    /// 目标游戏标识（必须为 `"minecraft"`）。
    pub(crate) game: String,
    /// 整合包版本号。
    pub(crate) version_id: String,
    /// 整合包显示名称。
    pub(crate) name: String,
    /// 可选整合包简介。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) summary: Option<String>,
    /// 远程下载文件条目列表。
    #[serde(default)]
    pub(crate) files: Vec<MrpackFile>,
    /// 目标 Minecraft 与 Mod Loader 依赖映射。
    #[serde(default)]
    pub(crate) dependencies: BTreeMap<String, String>,
}

/// `.mrpack` 环境支持枚举。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum MrpackEnvSupport {
    /// 必需。
    #[default]
    Required,
    /// 可选。
    Optional,
    /// 不支持（如纯服务端文件在客户端需跳过）。
    Unsupported,
    /// 未知值兜底。
    #[serde(other)]
    Unknown,
}

/// `.mrpack` 单文件客户端/服务端环境声明。
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub(crate) struct MrpackFileEnv {
    /// 客户端支持状态。
    #[serde(default)]
    pub(crate) client: MrpackEnvSupport,
    /// 服务端支持状态。
    #[serde(default)]
    pub(crate) server: MrpackEnvSupport,
}

/// `.mrpack` 单文件完整性哈希。
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub(crate) struct MrpackHashes {
    /// 小写十六进制 SHA-1。
    #[serde(default)]
    pub(crate) sha1: String,
    /// 小写十六进制 SHA-512。
    #[serde(default)]
    pub(crate) sha512: String,
}

/// `.mrpack` 远程下载文件清单条目。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct MrpackFile {
    /// 相对于实例根目录的安装路径（统一 `/` 分隔）。
    pub(crate) path: String,
    /// 完整性校验哈希。
    pub(crate) hashes: MrpackHashes,
    /// 可选客户端/服务端环境声明。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) env: Option<MrpackFileEnv>,
    /// 候选远程下载 URL 列表（按顺序回退）。
    #[serde(default)]
    pub(crate) downloads: Vec<String>,
    /// 预期文件字节大小。
    #[serde(default)]
    pub(crate) file_size: u64,
}

/// 从 `dependencies` 字段解析出的强类型 Minecraft 与 Mod Loader 依赖。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ParsedPackDependencies {
    /// 目标 Minecraft 原版版本号。
    pub(crate) mc_version: String,
    /// 目标 Mod Loader 规格（原版 / Fabric / NeoForge / Forge）。
    pub(crate) loader: LoaderSpec,
}

/// 校验 [`MrpackIndex`] 头字段与依赖映射，并解析为 [`ParsedPackDependencies`]。
pub(crate) fn parse_pack_dependencies(index: &MrpackIndex) -> Result<ParsedPackDependencies> {
    if index.format_version != 1 {
        return Err(ContentError::Modpack {
            detail: format!("unsupported mrpack formatVersion: {}", index.format_version),
        });
    }
    if index.game != "minecraft" {
        return Err(ContentError::Modpack {
            detail: format!("unsupported mrpack game: {}", index.game),
        });
    }

    let mc_version = index
        .dependencies
        .get("minecraft")
        .map(String::as_str)
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .ok_or_else(|| ContentError::Modpack {
            detail: "mrpack dependencies missing 'minecraft' version".to_owned(),
        })?
        .to_owned();

    let mut matched_loader: Option<LoaderSpec> = None;
    for (key, raw_ver) in &index.dependencies {
        if key == "minecraft" {
            continue;
        }
        let ver = raw_ver.trim();
        if ver.is_empty() {
            return Err(ContentError::Modpack {
                detail: format!("mrpack dependency '{key}' has empty version"),
            });
        }
        let kind = match key.as_str() {
            "fabric-loader" => LoaderKind::Fabric,
            "neoforge" => LoaderKind::NeoForge,
            "forge" => LoaderKind::Forge,
            other => {
                return Err(ContentError::Modpack {
                    detail: format!("unsupported mrpack loader dependency: '{other}'"),
                });
            }
        };
        if matched_loader.is_some() {
            return Err(ContentError::Modpack {
                detail: "mrpack declares multiple mod loader dependencies".to_owned(),
            });
        }
        matched_loader = Some(LoaderSpec::new(kind, ver));
    }

    Ok(ParsedPackDependencies {
        mc_version,
        loader: matched_loader.unwrap_or_else(LoaderSpec::vanilla),
    })
}

/// `.mrpack` 导入选项。
#[derive(Clone)]
pub struct MrpackImportOptions {
    /// 可选自定义实例显示名（为空时使用 `index.name`）。
    pub instance_name: Option<String>,
    /// 可选显式指定新实例稳定 ID。
    pub custom_id: Option<String>,
    /// 是否自动安装对应的 Minecraft 原版与 Mod Loader（默认 `true`）。
    pub install_game_and_loader: bool,
    /// 执行 NeoForge / Forge 安装器时使用的 Java 路径（缺失时自动探测）。
    pub java_executable: Option<PathBuf>,
    /// 可选覆写原版安装选项（用于测试指向 `wiremock` 清单）。
    pub vanilla_options: Option<InstallOptions>,
    /// 可选覆写镜像源路由器（同时作用于原版、Loader 与整合包远程文件下载）。
    pub mirror: Option<Arc<dyn MirrorProvider>>,
    /// 原版与 Loader 下载器配置。
    pub downloader_config: DownloaderConfig,
    /// 整合包 `files` 并发下载上限。
    pub max_concurrency: usize,
    /// `overrides/` 与 `client-overrides/` 累计最大解压字节数（防 Zip Bomb）。
    pub max_override_bytes: u64,
}

impl Default for MrpackImportOptions {
    fn default() -> Self {
        Self {
            instance_name: None,
            custom_id: None,
            install_game_and_loader: true,
            java_executable: None,
            vanilla_options: None,
            mirror: None,
            downloader_config: DownloaderConfig::default(),
            max_concurrency: DEFAULT_MRPACK_CONCURRENCY,
            max_override_bytes: DEFAULT_MAX_OVERRIDE_BYTES,
        }
    }
}

/// `.mrpack` 导入执行报告。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MrpackImportReport {
    /// 新创建的独立实例记录。
    pub instance: InstanceRecord,
    /// 整合包名称。
    pub pack_name: String,
    /// 整合包版本号。
    pub pack_version: String,
    /// 目标 Minecraft 原版版本号。
    pub mc_version: String,
    /// 目标 Mod Loader 规格。
    pub loader: LoaderSpec,
    /// 实际经网络下载的远程文件数。
    pub downloaded_files: usize,
    /// 命中全局资源库去重跳过下载的文件数。
    pub deduplicated_files: usize,
    /// 因 `client == unsupported` 跳过的纯服务端文件数。
    pub skipped_server_only_files: usize,
    /// 从 `overrides/` 与 `client-overrides/` 安全解压的文件数。
    pub extracted_override_files: usize,
    /// 是否执行了原版游戏资产安装。
    pub installed_game: bool,
    /// 是否执行了 Mod Loader 安装。
    pub installed_loader: bool,
}

/// 导出 `.mrpack` 时包含的托管内容资源开关（`mods/`、`resourcepacks/`、`shaderpacks/`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ExportContentIncludes {
    /// 是否包含 `mods/`。
    pub mods: bool,
    /// 是否包含 `resourcepacks/`。
    pub resourcepacks: bool,
    /// 是否包含 `shaderpacks/`。
    pub shaderpacks: bool,
}

impl Default for ExportContentIncludes {
    fn default() -> Self {
        Self {
            mods: true,
            resourcepacks: true,
            shaderpacks: true,
        }
    }
}

/// 导出 `.mrpack` 时包含的实例本地配置与存档开关（`config/`、`options.txt`、`saves/`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ExportInstanceIncludes {
    /// 是否包含 `config/`。
    pub config: bool,
    /// 是否包含 `options.txt`。
    pub options_txt: bool,
    /// 是否包含 `saves/`（默认 `false`）。
    pub saves: bool,
}

impl Default for ExportInstanceIncludes {
    fn default() -> Self {
        Self {
            config: true,
            options_txt: true,
            saves: false,
        }
    }
}

/// 导出整合包时包含内容开关。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ExportIncludeOptions {
    /// 托管内容目录开关（模组、资源包、光影包）。
    pub content: ExportContentIncludes,
    /// 实例本地数据开关（配置目录、`options.txt`、世界存档）。
    pub instance: ExportInstanceIncludes,
    /// 是否包含 `.disabled` 禁用的资源文件（默认 `false`）。
    pub include_disabled: bool,
    /// 是否包含多人服务器列表文件（`servers.dat`，默认 `false`）。
    pub include_servers: bool,
    /// 是否包含 TaCZ 枪包目录（`tacz/`，默认 `false`）。
    pub include_tacz: bool,
    /// 额外要打包进 `overrides/` 的实例相对文件或目录路径。
    pub extra_paths: Vec<String>,
}

/// 整合包导出选项。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MrpackExportOptions {
    /// 目标导出格式（默认 `SilexZip`）。
    pub format: ExportFormat,
    /// 整合包名称（为空时回退使用实例显示名）。
    pub pack_name: Option<String>,
    /// 整合包版本号（默认 `"1.0.0"`）。
    pub pack_version: String,
    /// 可选整合包简介。
    pub summary: Option<String>,
    /// 包含内容开关。
    pub include: ExportIncludeOptions,
    /// 是否通过 Modrinth SHA-512 批量反查自动瘦身远程文件（默认 `true`）。
    pub resolve_modrinth_online: bool,
    /// 可选内置打包的启动器可执行文件路径（仅在 [`ExportFormat::SilexZip`] 下生效）。
    pub launcher_executable: Option<PathBuf>,
}

impl Default for MrpackExportOptions {
    fn default() -> Self {
        Self {
            format: ExportFormat::SilexZip,
            pack_name: None,
            pack_version: "1.0.0".to_owned(),
            summary: None,
            include: ExportIncludeOptions::default(),
            resolve_modrinth_online: true,
            launcher_executable: None,
        }
    }
}

/// 整合包导出执行报告。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MrpackExportReport {
    /// 最终生成的整合包文件路径。
    pub output_path: PathBuf,
    /// 写入 `modrinth.index.json` 的远程瘦身文件数量。
    pub remote_file_count: usize,
    /// 打包进 `overrides/` 的本地文件数量。
    pub override_file_count: usize,
    /// 打包进 `overrides/` 的原始字节总量。
    pub total_override_bytes: u64,
    /// 输出归档文件大小（字节）。
    pub archive_size_bytes: u64,
    /// 是否已在压缩包根目录内置启动器可执行文件。
    pub bundled_launcher: bool,
}

//! Minecraft 单版本元数据（`<version>.json`）强类型模型与镜像拉取。
//!
//! 完整兼容老版 `minecraftArguments`（如 1.8.9）与新版 `arguments.{jvm,game}`（如 1.21.4），
//! 并支持 `inheritsFrom` 与 `jar` 字段供 Mod Loader 继承链解析。

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::error::{CoreError, Result};
use crate::minecraft::manifest::VersionType;
use crate::minecraft::rules::{Rule, RuleContext, evaluate_rules};
use crate::net::{MirrorProvider, ResourceKind};

/// 远古版本缺失 `javaVersion` 字段时的默认 Java 主版本号（Java 8）。
pub const DEFAULT_LEGACY_JAVA_MAJOR_VERSION: u32 = 8;

/// 单版本元数据 `<version>.json` 完整模型。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VersionMetadata {
    /// 版本唯一 ID（如 `1.21.4`、`1.8.9`）。
    pub id: String,
    /// 继承的父版本 ID（供 Fabric / NeoForge / Forge / OptiFine 等 Mod Loader 继承）。
    #[serde(rename = "inheritsFrom", default)]
    pub inherits_from: Option<String>,
    /// 实际客户端本体 JAR 所属的版本 ID（未指定时回退为 `id`）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub jar: Option<String>,
    /// 版本类型（如 `release` / `snapshot`）。
    #[serde(rename = "type", default)]
    pub version_type: Option<VersionType>,
    /// 游戏主入口类名（子版本可省略以继承父版本）。
    #[serde(rename = "mainClass", default)]
    pub main_class: String,
    /// 老版（1.12.2 及以前）空格分隔的游戏参数模板字符串。
    #[serde(rename = "minecraftArguments", default)]
    pub minecraft_arguments: Option<String>,
    /// 新版（1.13+）结构化 JVM 与游戏参数列表。
    #[serde(default)]
    pub arguments: Option<VersionArguments>,
    /// 资源索引（`assetIndex`）下载元信息。
    #[serde(rename = "assetIndex", default)]
    pub asset_index: Option<AssetIndexInfo>,
    /// 资源索引名称（如 `1.8`、`19`）。
    #[serde(default)]
    pub assets: Option<String>,
    /// 客户端/服务端本体下载信息。
    #[serde(default)]
    pub downloads: Option<VersionDownloads>,
    /// 官方推荐的 Java 运行时版本信息（老版本通常缺失，默认按 Java 8 处理）。
    #[serde(rename = "javaVersion", default)]
    pub java_version: Option<JavaVersionInfo>,
    /// 依赖库与 natives 列表。
    #[serde(default)]
    pub libraries: Vec<Library>,
    /// 合规等级字段（可选）。
    #[serde(rename = "complianceLevel", default)]
    pub compliance_level: Option<u32>,
    /// 元数据更新时间（可选）。
    #[serde(default)]
    pub time: Option<String>,
    /// 版本发布时间（可选）。
    #[serde(rename = "releaseTime", default)]
    pub release_time: Option<String>,
}

impl VersionMetadata {
    /// 从 JSON 字符串反序列化单版本元数据。
    pub fn from_json_str(raw: &str) -> Result<Self> {
        serde_json::from_str(raw).map_err(|err| CoreError::InvalidMetadata {
            detail: format!("failed to parse version metadata json: {err}"),
        })
    }

    /// 从本地 `<version>.json` 文件读取并解析单版本元数据。
    pub fn load_from_file(path: &Path) -> Result<Self> {
        let raw = fs::read_to_string(path).map_err(|source| CoreError::Io {
            path: path.to_path_buf(),
            source,
        })?;
        Self::from_json_str(&raw)
    }

    /// 返回实际应加载的客户端本体 JAR 所属版本 ID（优先返回非空 `jar`，否则回退为 `id`）。
    pub fn effective_jar_id(&self) -> &str {
        self.jar
            .as_deref()
            .filter(|id| !id.trim().is_empty())
            .unwrap_or(&self.id)
    }

    /// 返回当前版本要求的最低 Java 主版本号（缺失 `javaVersion` 时默认返回 8）。
    pub fn required_java_major_version(&self) -> u32 {
        self.java_version
            .as_ref()
            .map(|info| info.major_version)
            .unwrap_or(DEFAULT_LEGACY_JAVA_MAJOR_VERSION)
    }

    /// 判断当前版本是否支持 1.20+ 单人存档 QuickPlay（`--quickPlaySingleplayer`）。
    ///
    /// 若 `arguments.game` 已声明 `is_quick_play_singleplayer` 条件或 `${quickPlaySingleplayer}`
    /// 占位符，直接返回 `true`；否则按 [`super::version_supports_quick_play`] 校验实际客户端版本号。
    pub fn supports_quick_play(&self) -> bool {
        if let Some(args) = &self.arguments
            && args
                .game
                .iter()
                .any(super::quick_play::entry_references_quick_play_singleplayer)
        {
            return true;
        }
        super::quick_play::version_supports_quick_play(self.effective_jar_id())
    }

    /// 根据规则上下文展开生效的游戏参数模板列表（同时兼容新旧两种格式）。
    pub fn resolved_game_arguments(&self, ctx: &RuleContext) -> Vec<String> {
        if let Some(args) = &self.arguments {
            return expand_argument_entries(&args.game, ctx);
        }
        if let Some(legacy) = &self.minecraft_arguments {
            return legacy.split_whitespace().map(str::to_owned).collect();
        }
        Vec::new()
    }

    /// 根据规则上下文展开生效的 JVM 参数模板列表（老版本无 `arguments.jvm` 时返回空列表）。
    pub fn resolved_jvm_arguments(&self, ctx: &RuleContext) -> Vec<String> {
        match &self.arguments {
            Some(args) => expand_argument_entries(&args.jvm, ctx),
            None => Vec::new(),
        }
    }
}

/// 新版 `<version>.json` 的 `arguments` 节点。
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct VersionArguments {
    /// 游戏本体参数列表。
    #[serde(default)]
    pub game: Vec<ArgumentEntry>,
    /// JVM 启动参数列表。
    #[serde(default)]
    pub jvm: Vec<ArgumentEntry>,
}

/// 单条参数定义（纯字符串或带 `rules` 条件的字符串/字符串数组）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum ArgumentEntry {
    /// 无条件直接追加的单个参数。
    Simple(String),
    /// 满足 `rules` 时才追加的参数项。
    Conditional {
        /// 生效条件列表。
        #[serde(default)]
        rules: Vec<Rule>,
        /// 参数值（单个或多个）。
        value: ArgumentValue,
    },
}

impl ArgumentEntry {
    /// 按规则上下文评估本参数项，返回生效的参数片段。
    pub fn evaluate(&self, ctx: &RuleContext) -> Vec<String> {
        match self {
            Self::Simple(val) => vec![val.clone()],
            Self::Conditional { rules, value } => {
                if evaluate_rules(rules, ctx) {
                    value.as_vec()
                } else {
                    Vec::new()
                }
            }
        }
    }
}

/// 条件参数的值形式（单字符串或字符串数组）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum ArgumentValue {
    /// 单个参数字符串。
    Single(String),
    /// 多个参数字符串。
    Multiple(Vec<String>),
}

impl ArgumentValue {
    /// 统一展开为参数向量。
    pub fn as_vec(&self) -> Vec<String> {
        match self {
            Self::Single(s) => vec![s.clone()],
            Self::Multiple(list) => list.clone(),
        }
    }
}

/// `assetIndex` 资源索引元数据。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AssetIndexInfo {
    /// 资源索引 ID（如 `1.8`、`19`）。
    pub id: String,
    /// 资源索引 JSON 的 SHA-1 摘要（容错可选）。
    #[serde(default)]
    pub sha1: Option<String>,
    /// 资源索引 JSON 文件字节数（容错可选）。
    #[serde(default)]
    pub size: Option<u64>,
    /// 全部资源对象合计字节数（容错可选）。
    #[serde(rename = "totalSize", default)]
    pub total_size: Option<u64>,
    /// 资源索引官方下载地址。
    pub url: String,
}

/// 版本本体 `downloads` 节点。
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct VersionDownloads {
    /// 客户端本体 `client.jar` 下载信息。
    #[serde(default)]
    pub client: Option<DownloadArtifact>,
    /// 客户端混淆映射下载信息。
    #[serde(default)]
    pub client_mappings: Option<DownloadArtifact>,
    /// 服务端本体下载信息。
    #[serde(default)]
    pub server: Option<DownloadArtifact>,
    /// 服务端混淆映射下载信息。
    #[serde(default)]
    pub server_mappings: Option<DownloadArtifact>,
}

/// 单个可下载工件的元信息（对远古版本或第三方库缺失的 `sha1`/`size` 保持 `Option` 容错）。
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct DownloadArtifact {
    /// 相对存储路径（依赖库工件通常提供）。
    #[serde(default)]
    pub path: Option<String>,
    /// 预期 SHA-1 十六进制摘要（可选）。
    #[serde(default)]
    pub sha1: Option<String>,
    /// 预期文件字节数（可选）。
    #[serde(default)]
    pub size: Option<u64>,
    /// 官方下载地址（可选，缺失时可结合 Maven 坐标与仓库基址推算）。
    #[serde(default)]
    pub url: Option<String>,
}

/// `javaVersion` 运行时版本要求节点。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct JavaVersionInfo {
    /// Mojang 运行时组件名（如 `java-runtime-delta`、`jre-legacy`）。
    #[serde(default)]
    pub component: Option<String>,
    /// 要求的 Java 主版本号（如 `8`、`17`、`21`）。
    #[serde(rename = "majorVersion")]
    pub major_version: u32,
}

/// 单个依赖库条目。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Library {
    /// Maven 坐标（`group:artifact:version[:classifier][@ext]`）。
    pub name: String,
    /// 依赖库下载工件信息（含主工件与旧版 `classifiers`）。
    #[serde(default)]
    pub downloads: Option<LibraryDownloads>,
    /// 第三方自定义 Maven 仓库基址（如 Fabric / Forge 扩展库）。
    #[serde(default)]
    pub url: Option<String>,
    /// 旧版操作系统到 natives classifier 的映射表（如 `windows -> natives-windows-${arch}`）。
    #[serde(default)]
    pub natives: BTreeMap<String, String>,
    /// 旧版 natives 解压排除规则。
    #[serde(default)]
    pub extract: Option<LibraryExtract>,
    /// 适用平台规则列表。
    #[serde(default)]
    pub rules: Vec<Rule>,
}

/// 依赖库下载工件集合。
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct LibraryDownloads {
    /// 主 JAR 工件信息。
    #[serde(default)]
    pub artifact: Option<DownloadArtifact>,
    /// 按 classifier 索引的附加工件（主要用于旧版原生库 natives）。
    #[serde(default)]
    pub classifiers: BTreeMap<String, DownloadArtifact>,
}

/// 旧版 natives 解压过滤规则。
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct LibraryExtract {
    /// 解压时需跳过的路径前缀（通常包含 `META-INF/`）。
    #[serde(default)]
    pub exclude: Vec<String>,
}

/// 通过 [`MirrorProvider`] 从官方/镜像源拉取并解析 `<version>.json`。
pub async fn fetch_version_metadata(
    client: &reqwest::Client,
    mirror: &dyn MirrorProvider,
    official_url: &str,
) -> Result<VersionMetadata> {
    let candidates = mirror.resolve_candidates(ResourceKind::VersionMetadata, official_url)?;
    if candidates.is_empty() {
        return Err(CoreError::Mirror {
            url: official_url.to_owned(),
            detail: "mirror provider returned no candidate urls".to_owned(),
        });
    }

    let mut last_url = official_url.to_owned();
    let mut last_detail = String::new();

    for candidate in candidates {
        last_url = candidate.clone();
        let response = match client.get(&candidate).send().await {
            Ok(resp) => resp,
            Err(err) => {
                last_detail = format!("request error: {err}");
                continue;
            }
        };

        let status = response.status();
        if !status.is_success() {
            last_detail = format!("unexpected http status {status}");
            continue;
        }

        let body = match response.text().await {
            Ok(text) => text,
            Err(err) => {
                last_detail = format!("failed to read response body: {err}");
                continue;
            }
        };

        match VersionMetadata::from_json_str(&body) {
            Ok(meta) => return Ok(meta),
            Err(err) => {
                last_detail = err.to_string();
            }
        }
    }

    Err(CoreError::Mirror {
        url: last_url,
        detail: last_detail,
    })
}

/// 展开参数条目列表。
fn expand_argument_entries(entries: &[ArgumentEntry], ctx: &RuleContext) -> Vec<String> {
    let mut out = Vec::new();
    for entry in entries {
        out.extend(entry.evaluate(ctx));
    }
    out
}

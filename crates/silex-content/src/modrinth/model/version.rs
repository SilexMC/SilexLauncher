//! Modrinth 版本详情、依赖、文件与哈希更新检测模型。

use serde::{Deserialize, Serialize};

/// Modrinth 版本发布通道类型。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum VersionType {
    /// 正式版。
    Release,
    /// 测试版。
    Beta,
    /// 早期预览版。
    Alpha,
    /// 未知发布通道。
    #[default]
    #[serde(other)]
    Unknown,
}

/// Modrinth 版本依赖关系类型。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DependencyType {
    /// 必需前置依赖。
    Required,
    /// 可选依赖。
    Optional,
    /// 不兼容冲突项。
    Incompatible,
    /// 已内嵌依赖。
    Embedded,
    /// 未知依赖类型兜底。
    #[default]
    #[serde(other)]
    Unknown,
}

/// Modrinth 版本依赖项。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct VersionDependency {
    /// 可选精确依赖版本 ID。
    pub version_id: Option<String>,
    /// 依赖项目 ID。
    pub project_id: Option<String>,
    /// 可选依赖文件名提示。
    pub file_name: Option<String>,
    /// 依赖关系类型。
    pub dependency_type: DependencyType,
}

/// Modrinth 版本文件哈希集合。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct FileHashes {
    /// 小写十六进制 SHA-512 摘要。
    pub sha512: String,
    /// 小写十六进制 SHA-1 摘要。
    pub sha1: String,
}

/// Modrinth 版本下载文件元数据。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct VersionFile {
    /// 文件哈希集合。
    pub hashes: FileHashes,
    /// 官方 CDN 下载 URL。
    pub url: String,
    /// 建议落盘文件名。
    pub filename: String,
    /// 是否为主文件。
    pub primary: bool,
    /// 文件字节大小。
    pub size: u64,
    /// 可选文件类型提示。
    pub file_type: Option<String>,
}

/// Modrinth 项目版本详情。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ProjectVersion {
    /// 版本 ID。
    pub id: String,
    /// 所属项目 ID。
    pub project_id: String,
    /// 版本显示名称。
    pub name: String,
    /// 语义版本号。
    pub version_number: String,
    /// 更新日志（Markdown）。
    pub changelog: Option<String>,
    /// 依赖项列表。
    pub dependencies: Vec<VersionDependency>,
    /// 兼容的 Minecraft 版本列表。
    pub game_versions: Vec<String>,
    /// 发布的版本通道。
    pub version_type: VersionType,
    /// 兼容的加载器列表。
    pub loaders: Vec<String>,
    /// 是否精选。
    pub featured: bool,
    /// 发布时间（RFC 3339）。
    pub date_published: Option<String>,
    /// 下载次数。
    pub downloads: u64,
    /// 关联下载文件列表。
    pub files: Vec<VersionFile>,
}

impl ProjectVersion {
    /// 返回版本主文件（优先 `primary == true`，否则回退首个文件）。
    pub fn primary_file(&self) -> Option<&VersionFile> {
        self.files
            .iter()
            .find(|file| file.primary)
            .or_else(|| self.files.first())
    }
}

/// `/project/{id}/version` 过滤查询参数。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ListVersionsQuery {
    /// 可选按加载器筛选。
    pub loaders: Vec<String>,
    /// 可选按游戏版本筛选。
    pub game_versions: Vec<String>,
    /// 可选仅筛选精选版本。
    pub featured: Option<bool>,
    /// 是否在版本列表响应中包含更新日志（设为 `Some(false)` 可显著减小响应体积）。
    pub include_changelog: Option<bool>,
}

impl ListVersionsQuery {
    /// 构造默认不包含更新日志（`include_changelog = Some(false)`）的版本列表查询参数。
    pub fn without_changelog() -> Self {
        Self {
            include_changelog: Some(false),
            ..Self::default()
        }
    }
}

/// 防御性清空版本列表中的 `changelog` 字段，防止镜像源忽略 `include_changelog=false` 参数导致大体积文本回流。
pub fn strip_versions_changelog(versions: &mut [ProjectVersion]) {
    for version in versions {
        version.changelog = None;
    }
}

/// Modrinth 哈希反查支持的摘要算法。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum HashAlgorithmKind {
    /// SHA-1 摘要。
    Sha1,
    /// SHA-512 摘要。
    Sha512,
}

impl HashAlgorithmKind {
    /// 返回 Modrinth API 使用的小写算法名。
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Sha1 => "sha1",
            Self::Sha512 => "sha512",
        }
    }
}

/// `POST /version_files/update` 批量更新检测请求参数。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LatestVersionsRequest {
    /// 本地资源文件摘要列表。
    pub hashes: Vec<String>,
    /// 摘要算法（推荐使用 [`HashAlgorithmKind::Sha512`]）。
    pub algorithm: HashAlgorithmKind,
    /// 可选目标加载器筛选列表。
    pub loaders: Vec<String>,
    /// 可选目标游戏版本筛选列表。
    pub game_versions: Vec<String>,
}

impl LatestVersionsRequest {
    /// 使用 SHA-512 构造默认更新检测请求。
    pub fn sha512(hashes: Vec<String>) -> Self {
        Self {
            hashes,
            algorithm: HashAlgorithmKind::Sha512,
            loaders: Vec::new(),
            game_versions: Vec::new(),
        }
    }
}

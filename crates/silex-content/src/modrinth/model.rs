//! Modrinth v2 强类型数据模型与查询参数构造器。

use serde::{Deserialize, Serialize};

use crate::store::ResourceKind;

/// Modrinth 社区资源项目类型（覆盖 v0.2 必做的 5 类资源）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ProjectType {
    /// 模组。
    Mod,
    /// 整合包。
    Modpack,
    /// 资源包。
    ResourcePack,
    /// 光影包。
    Shader,
    /// 数据包。
    DataPack,
    /// 未来新增或未知的项目类型兜底。
    #[serde(other)]
    Unknown,
}

impl ProjectType {
    /// 返回 Modrinth v2 API 使用的小写类型标识。
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Mod => "mod",
            Self::Modpack => "modpack",
            Self::ResourcePack => "resourcepack",
            Self::Shader => "shader",
            Self::DataPack => "datapack",
            Self::Unknown => "unknown",
        }
    }

    /// 映射为本地全局资源库的 [`ResourceKind`]（整合包与未知类型返回 `None`）。
    pub const fn to_resource_kind(self) -> Option<ResourceKind> {
        match self {
            Self::Mod => Some(ResourceKind::Mod),
            Self::ResourcePack => Some(ResourceKind::ResourcePack),
            Self::Shader => Some(ResourceKind::ShaderPack),
            Self::DataPack => Some(ResourceKind::DataPack),
            Self::Modpack | Self::Unknown => None,
        }
    }
}

/// Modrinth 搜索排序维度。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SearchSort {
    /// 综合相关性（默认）。
    #[default]
    Relevance,
    /// 下载量降序。
    Downloads,
    /// 关注数降序。
    Follows,
    /// 发布时间最新。
    Newest,
    /// 更新时间最新。
    Updated,
}

impl SearchSort {
    /// 返回 Modrinth API `index` 参数值。
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Relevance => "relevance",
            Self::Downloads => "downloads",
            Self::Follows => "follows",
            Self::Newest => "newest",
            Self::Updated => "updated",
        }
    }
}

/// Modrinth `/search` 查询请求参数。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchQuery {
    /// 可选关键词。
    pub query: Option<String>,
    /// 可选项目类型筛选。
    pub project_type: Option<ProjectType>,
    /// 可选 Minecraft 游戏版本列表（组内为 OR 语义）。
    pub game_versions: Vec<String>,
    /// 可选加载器列表（如 `fabric`、`neoforge`、`forge`；组内为 OR 语义）。
    pub loaders: Vec<String>,
    /// 可选分类标签列表（多项之间为 AND 语义）。
    pub categories: Vec<String>,
    /// 附加原始 facets 组（每组内部为 OR，组间为 AND）。
    pub extra_facets: Vec<Vec<String>>,
    /// 排序维度。
    pub index: SearchSort,
    /// 分页偏移量。
    pub offset: u32,
    /// 单页返回条数（请求时自动钳制在 `1..=100`）。
    pub limit: u32,
}

impl Default for SearchQuery {
    fn default() -> Self {
        Self {
            query: None,
            project_type: None,
            game_versions: Vec::new(),
            loaders: Vec::new(),
            categories: Vec::new(),
            extra_facets: Vec::new(),
            index: SearchSort::Relevance,
            offset: 0,
            limit: 20,
        }
    }
}

impl SearchQuery {
    /// 构造规范化后的 Modrinth facets 二维数组（组内 OR、组间 AND）。
    pub fn build_facets(&self) -> Vec<Vec<String>> {
        let mut facets = Vec::new();

        if let Some(project_type) = self.project_type
            && project_type != ProjectType::Unknown
        {
            facets.push(vec![format!("project_type:{}", project_type.as_str())]);
        }

        let versions: Vec<String> = self
            .game_versions
            .iter()
            .map(|v| v.trim())
            .filter(|v| !v.is_empty())
            .map(|v| format!("versions:{v}"))
            .collect();
        if !versions.is_empty() {
            facets.push(versions);
        }

        let loaders: Vec<String> = self
            .loaders
            .iter()
            .map(|l| l.trim().to_ascii_lowercase())
            .filter(|l| !l.is_empty())
            .map(|l| format!("categories:{l}"))
            .collect();
        if !loaders.is_empty() {
            facets.push(loaders);
        }

        for category in &self.categories {
            let trimmed = category.trim();
            if !trimmed.is_empty() {
                facets.push(vec![format!("categories:{trimmed}")]);
            }
        }

        for group in &self.extra_facets {
            let cleaned: Vec<String> = group
                .iter()
                .map(|item| item.trim())
                .filter(|item| !item.is_empty())
                .map(str::to_owned)
                .collect();
            if !cleaned.is_empty() {
                facets.push(cleaned);
            }
        }

        facets
    }

    /// 将 facets 序列化为 JSON 字符串（无有效筛选条件时返回 `None`）。
    pub fn build_facets_json(&self) -> Option<String> {
        let facets = self.build_facets();
        if facets.is_empty() {
            return None;
        }
        serde_json::to_string(&facets).ok()
    }

    /// 返回钳制到 Modrinth API 合法范围 `1..=100` 的单页条数。
    pub fn effective_limit(&self) -> u32 {
        self.limit.clamp(1, 100)
    }
}

/// Modrinth `/search` 响应结果。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SearchResult {
    /// 当前页命中的项目摘要列表。
    pub hits: Vec<SearchHit>,
    /// 当前偏移量。
    pub offset: u32,
    /// 当前分页上限。
    pub limit: u32,
    /// 总命中条目数。
    pub total_hits: u32,
}

/// Modrinth 搜索结果单条项目摘要。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SearchHit {
    /// 项目 ID。
    pub project_id: String,
    /// URL slug。
    pub slug: String,
    /// 项目类型。
    pub project_type: Option<ProjectType>,
    /// 展示标题。
    pub title: String,
    /// 简介文本。
    pub description: String,
    /// 作者名称。
    pub author: String,
    /// 全部分类与加载器标签。
    pub categories: Vec<String>,
    /// 推荐展示的分类标签。
    pub display_categories: Vec<String>,
    /// 支持的游戏版本列表。
    pub versions: Vec<String>,
    /// 总下载量。
    pub downloads: u64,
    /// 总关注量。
    pub follows: u64,
    /// 图标地址。
    pub icon_url: Option<String>,
    /// 最新版本 ID。
    pub latest_version: Option<String>,
    /// 创建时间（RFC 3339）。
    pub date_created: Option<String>,
    /// 更新时间（RFC 3339）。
    pub date_modified: Option<String>,
    /// 客户端兼容性（如 `required` / `optional` / `unsupported`）。
    pub client_side: Option<String>,
    /// 服务端兼容性。
    pub server_side: Option<String>,
    /// 开源协议标识。
    pub license: Option<String>,
}

/// Modrinth 项目画廊图片项。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ProjectGalleryImage {
    /// 图片 URL。
    pub url: String,
    /// 是否精选。
    pub featured: bool,
    /// 图片标题。
    pub title: Option<String>,
    /// 图片描述。
    pub description: Option<String>,
    /// 上传时间（RFC 3339）。
    pub created: Option<String>,
    /// 排序权重。
    pub ordering: i64,
}

/// Modrinth `/project/{id}` 项目详情。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ProjectDetail {
    /// 项目 ID。
    pub id: String,
    /// URL slug。
    pub slug: String,
    /// 项目类型。
    pub project_type: Option<ProjectType>,
    /// 展示标题。
    pub title: String,
    /// 简短描述。
    pub description: String,
    /// Markdown 正文说明。
    pub body: String,
    /// 主分类标签。
    pub categories: Vec<String>,
    /// 附加分类标签。
    pub additional_categories: Vec<String>,
    /// 支持的加载器列表。
    pub loaders: Vec<String>,
    /// 支持的 Minecraft 版本列表。
    pub game_versions: Vec<String>,
    /// 项目关联的版本 ID 列表。
    pub versions: Vec<String>,
    /// 总下载量。
    pub downloads: u64,
    /// 总关注量。
    pub followers: u64,
    /// 图标地址。
    pub icon_url: Option<String>,
    /// 源码仓库地址。
    pub source_url: Option<String>,
    /// 问题追踪地址。
    pub issues_url: Option<String>,
    /// Wiki 地址。
    pub wiki_url: Option<String>,
    /// 客户端兼容性。
    pub client_side: Option<String>,
    /// 服务端兼容性。
    pub server_side: Option<String>,
    /// 审核状态。
    pub status: Option<String>,
    /// 发布时间（RFC 3339）。
    pub published: Option<String>,
    /// 更新时间（RFC 3339）。
    pub updated: Option<String>,
    /// 画廊图片列表。
    pub gallery: Vec<ProjectGalleryImage>,
}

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

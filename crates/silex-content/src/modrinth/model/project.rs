//! Modrinth 项目类型与详情数据模型。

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

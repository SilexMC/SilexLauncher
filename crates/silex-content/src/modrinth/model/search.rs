//! Modrinth `/search` 请求构造器与结果摘要模型。

use serde::{Deserialize, Serialize};

use super::project::ProjectType;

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
    pub(crate) fn build_facets(&self) -> Vec<Vec<String>> {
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
    pub(crate) fn build_facets_json(&self) -> Option<String> {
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

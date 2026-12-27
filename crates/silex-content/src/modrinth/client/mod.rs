//! Modrinth v2 强类型 HTTP 客户端（含限流感知重试、取消与响应体上限）。

mod dispatch;
mod http;

use std::collections::HashMap;
use std::fmt;
use std::sync::Arc;
use std::time::Duration;

use reqwest::Method;
use serde::Serialize;
use silex_core::net::MirrorProvider;
use tokio_util::sync::CancellationToken;

use crate::error::Result;
pub(crate) use crate::modrinth::client::http::validate_path_token;
use crate::modrinth::client::http::{
    RetryPolicy, api_err, clean_tokens, normalize_hashes, validate_hash_token,
};
use crate::modrinth::model::{
    HashAlgorithmKind, LatestVersionsRequest, ListVersionsQuery, ProjectDetail, ProjectVersion,
    SearchQuery, SearchResult,
};

/// Modrinth v2 官方 API 默认基址。
pub const DEFAULT_MODRINTH_API_BASE: &str = "https://api.modrinth.com/v2";

/// 单次批量哈希/ID 请求分批上限。
const BATCH_CHUNK_SIZE: usize = 256;

/// 默认响应体最大允许字节数（16 MiB）。
const DEFAULT_MAX_RESPONSE_BYTES: usize = 16 * 1024 * 1024;

/// 默认单次 API HTTP 尝试超时（8 秒），避免与大文件下载共用 30 秒超时导致卡死。
const DEFAULT_REQUEST_TIMEOUT: Duration = Duration::from_secs(8);

/// 默认多候选源 GET 请求对冲宽限期（600 毫秒）。
const DEFAULT_HEDGE_DELAY: Duration = Duration::from_millis(600);

/// HTTP 条件请求缓存验证器（`ETag` / `Last-Modified`）。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CacheValidators {
    /// 上次响应返回的 `ETag` 值。
    pub etag: Option<String>,
    /// 上次响应返回的 `Last-Modified` 值。
    pub last_modified: Option<String>,
}

/// HTTP 条件请求响应结果（区分 `304 Not Modified` 与 `2xx` 新内容）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConditionalResponse<T> {
    /// 服务端返回 HTTP 304 Not Modified，本地缓存依然有效。
    NotModified {
        /// 服务端可能刷新的 `ETag`。
        etag: Option<String>,
        /// 服务端可能刷新的 `Last-Modified`。
        last_modified: Option<String>,
    },
    /// 服务端返回 2xx 新内容。
    Modified {
        /// 解析后的响应数据。
        value: T,
        /// 响应头中的 `ETag`。
        etag: Option<String>,
        /// 响应头中的 `Last-Modified`。
        last_modified: Option<String>,
    },
}

/// [`ModrinthClient`] 可配置参数。
#[derive(Debug, Clone)]
pub struct ModrinthClientConfig {
    /// API 基址（不包含末尾斜杠）。
    pub base_url: String,
    /// 遇瞬态错误 / HTTP 429 / 5xx 时的最大重试次数。
    pub max_retries: usize,
    /// 指数退避初始间隔。
    pub initial_backoff: Duration,
    /// 指数退避与限流等待上限。
    pub max_backoff: Duration,
    /// 单次 API JSON 响应体最大允许字节数。
    pub max_response_bytes: usize,
    /// 单次 API HTTP 尝试超时时长（设为 `Duration::ZERO` 时不额外覆写客户端超时）。
    pub request_timeout: Duration,
    /// 多候选源 GET 请求的对冲宽限期（设为 `Duration::ZERO` 时关闭对冲竞速，按顺序回退）。
    pub hedge_delay: Duration,
}

impl Default for ModrinthClientConfig {
    fn default() -> Self {
        Self {
            base_url: DEFAULT_MODRINTH_API_BASE.to_owned(),
            max_retries: 3,
            initial_backoff: Duration::from_millis(250),
            max_backoff: Duration::from_secs(5),
            max_response_bytes: DEFAULT_MAX_RESPONSE_BYTES,
            request_timeout: DEFAULT_REQUEST_TIMEOUT,
            hedge_delay: DEFAULT_HEDGE_DELAY,
        }
    }
}

/// Modrinth v2 API 客户端。
///
/// 建议通过 `silex_core::net::build_http_client` 构建并注入共享 [`reqwest::Client`]，
/// 以复用统一的 `SilexLauncher/<ver>` `User-Agent`、超时与代理策略。
#[derive(Clone)]
pub struct ModrinthClient {
    pub(super) client: reqwest::Client,
    pub(super) config: ModrinthClientConfig,
    pub(super) mirror_provider: Option<Arc<dyn MirrorProvider>>,
}

impl fmt::Debug for ModrinthClient {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ModrinthClient")
            .field("client", &self.client)
            .field("config", &self.config)
            .field("has_mirror_provider", &self.mirror_provider.is_some())
            .finish()
    }
}

impl ModrinthClient {
    /// 使用默认官方 API 基址与重试配置构造客户端。
    pub fn new(client: reqwest::Client) -> Self {
        Self::with_config(client, ModrinthClientConfig::default())
    }

    /// 使用自定义配置（如 `wiremock` 基址或重试参数）构造客户端。
    pub fn with_config(client: reqwest::Client, mut config: ModrinthClientConfig) -> Self {
        config.base_url = config.base_url.trim_end_matches('/').to_owned();
        Self {
            client,
            config,
            mirror_provider: None,
        }
    }

    /// 配置可选的镜像源路由器；设置后 GET 请求将按策略依次尝试候选镜像并在异常时回退官方源。
    pub fn with_mirror_provider(mut self, mirror_provider: Arc<dyn MirrorProvider>) -> Self {
        self.mirror_provider = Some(mirror_provider);
        self
    }

    /// 返回可选的镜像源路由器句柄（供资源文件下载器解析 CDN 镜像候选地址）。
    pub(crate) fn mirror_provider(&self) -> Option<&Arc<dyn MirrorProvider>> {
        self.mirror_provider.as_ref()
    }

    /// 返回底层共享 HTTP 客户端引用。
    pub fn http_client(&self) -> &reqwest::Client {
        &self.client
    }

    /// 返回规范化后的 API 基址。
    pub fn base_url(&self) -> &str {
        &self.config.base_url
    }

    /// 搜索 Modrinth 社区资源（支持 5 类项目筛选、facets 与分页）。
    pub async fn search(
        &self,
        query: &SearchQuery,
        cancel: CancellationToken,
    ) -> Result<SearchResult> {
        let url = self.build_search_url(query)?;
        self.get_json(url, cancel).await
    }

    /// 带条件验证器（`ETag` / `Last-Modified`）搜索 Modrinth 社区资源。
    ///
    /// 若服务端返回 `304 Not Modified`，直接返回 [`ConditionalResponse::NotModified`]，
    /// 跳过响应体读取与 JSON 反序列化。
    pub async fn search_conditional(
        &self,
        query: &SearchQuery,
        validators: Option<&CacheValidators>,
        cancel: CancellationToken,
    ) -> Result<ConditionalResponse<SearchResult>> {
        let url = self.build_search_url(query)?;
        self.get_json_conditional(url, validators, cancel).await
    }

    /// 查询单个项目详情（接受项目 ID 或 URL slug）。
    pub async fn get_project(
        &self,
        id_or_slug: &str,
        cancel: CancellationToken,
    ) -> Result<ProjectDetail> {
        let url = self.build_project_url(id_or_slug)?;
        self.get_json(url, cancel).await
    }

    /// 带条件验证器（`ETag` / `Last-Modified`）查询单个项目详情。
    pub async fn get_project_conditional(
        &self,
        id_or_slug: &str,
        validators: Option<&CacheValidators>,
        cancel: CancellationToken,
    ) -> Result<ConditionalResponse<ProjectDetail>> {
        let url = self.build_project_url(id_or_slug)?;
        self.get_json_conditional(url, validators, cancel).await
    }

    /// 批量查询多个项目详情（空列表直接返回空向量）。
    pub async fn get_projects(
        &self,
        ids: &[String],
        cancel: CancellationToken,
    ) -> Result<Vec<ProjectDetail>> {
        let cleaned = clean_tokens(ids);
        if cleaned.is_empty() {
            return Ok(Vec::new());
        }
        let mut out = Vec::new();
        for chunk in cleaned.chunks(BATCH_CHUNK_SIZE) {
            let mut url = self.endpoint_url(&["projects"])?;
            let ids_json = serde_json::to_string(chunk).map_err(|err| api_err(None, &url, err))?;
            url.query_pairs_mut().append_pair("ids", &ids_json);
            let page: Vec<ProjectDetail> = self.get_json(url, cancel.clone()).await?;
            out.extend(page);
        }
        Ok(out)
    }

    /// 列出指定项目的版本列表（支持按加载器、游戏版本与精选标记过滤）。
    pub async fn list_project_versions(
        &self,
        id_or_slug: &str,
        filter: &ListVersionsQuery,
        cancel: CancellationToken,
    ) -> Result<Vec<ProjectVersion>> {
        let url = self.build_project_versions_url(id_or_slug, filter)?;
        self.get_json(url, cancel).await
    }

    /// 带条件验证器（`ETag` / `Last-Modified`）列出指定项目的版本列表。
    pub async fn list_project_versions_conditional(
        &self,
        id_or_slug: &str,
        filter: &ListVersionsQuery,
        validators: Option<&CacheValidators>,
        cancel: CancellationToken,
    ) -> Result<ConditionalResponse<Vec<ProjectVersion>>> {
        let url = self.build_project_versions_url(id_or_slug, filter)?;
        self.get_json_conditional(url, validators, cancel).await
    }

    /// 查询单个版本详情。
    pub async fn get_version(
        &self,
        version_id: &str,
        cancel: CancellationToken,
    ) -> Result<ProjectVersion> {
        let safe_id = validate_path_token("version id", version_id)?;
        let url = self.endpoint_url(&["version", safe_id])?;
        self.get_json(url, cancel).await
    }

    /// 批量查询多个版本详情（空列表直接返回空向量）。
    pub async fn get_versions(
        &self,
        version_ids: &[String],
        cancel: CancellationToken,
    ) -> Result<Vec<ProjectVersion>> {
        let cleaned = clean_tokens(version_ids);
        if cleaned.is_empty() {
            return Ok(Vec::new());
        }
        let mut out = Vec::new();
        for chunk in cleaned.chunks(BATCH_CHUNK_SIZE) {
            let mut url = self.endpoint_url(&["versions"])?;
            let ids_json = serde_json::to_string(chunk).map_err(|err| api_err(None, &url, err))?;
            url.query_pairs_mut().append_pair("ids", &ids_json);
            let page: Vec<ProjectVersion> = self.get_json(url, cancel.clone()).await?;
            out.extend(page);
        }
        Ok(out)
    }

    /// 按单个文件哈希反查 Modrinth 版本；未命中（HTTP 404）返回 `Ok(None)`。
    pub async fn get_version_by_hash(
        &self,
        hash: &str,
        algorithm: HashAlgorithmKind,
        cancel: CancellationToken,
    ) -> Result<Option<ProjectVersion>> {
        let normalized = validate_hash_token(hash, algorithm)?;
        let mut url = self.endpoint_url(&["version_file", &normalized])?;
        url.query_pairs_mut()
            .append_pair("algorithm", algorithm.as_str());
        self.request_json_optional(Method::GET, url, None::<&()>, cancel)
            .await
    }

    /// 按文件哈希批量反查对应的 Modrinth 版本（返回键统一为小写十六进制）。
    pub async fn get_versions_by_hashes(
        &self,
        hashes: &[String],
        algorithm: HashAlgorithmKind,
        cancel: CancellationToken,
    ) -> Result<HashMap<String, ProjectVersion>> {
        let cleaned = normalize_hashes(hashes, algorithm)?;
        if cleaned.is_empty() {
            return Ok(HashMap::new());
        }

        #[derive(Serialize)]
        struct Body<'a> {
            hashes: &'a [String],
            algorithm: HashAlgorithmKind,
        }

        let url = self.endpoint_url(&["version_files"])?;
        let mut combined = HashMap::new();
        for chunk in cleaned.chunks(BATCH_CHUNK_SIZE) {
            let body = Body {
                hashes: chunk,
                algorithm,
            };
            let page: HashMap<String, ProjectVersion> = self
                .request_json(Method::POST, url.clone(), Some(&body), cancel.clone())
                .await?;
            for (key, value) in page {
                combined.insert(key.to_ascii_lowercase(), value);
            }
        }
        Ok(combined)
    }

    /// 按文件哈希批量检测目标游戏版本与加载器下的最新可用版本（返回键统一为小写十六进制）。
    pub async fn get_latest_versions_by_hashes(
        &self,
        request: &LatestVersionsRequest,
        cancel: CancellationToken,
    ) -> Result<HashMap<String, ProjectVersion>> {
        let cleaned = normalize_hashes(&request.hashes, request.algorithm)?;
        if cleaned.is_empty() {
            return Ok(HashMap::new());
        }

        #[derive(Serialize)]
        struct Body<'a> {
            hashes: &'a [String],
            algorithm: HashAlgorithmKind,
            loaders: &'a [String],
            game_versions: &'a [String],
        }

        let loaders = clean_tokens(&request.loaders);
        let game_versions = clean_tokens(&request.game_versions);
        let url = self.endpoint_url(&["version_files", "update"])?;
        let mut combined = HashMap::new();
        for chunk in cleaned.chunks(BATCH_CHUNK_SIZE) {
            let body = Body {
                hashes: chunk,
                algorithm: request.algorithm,
                loaders: &loaders,
                game_versions: &game_versions,
            };
            let page: HashMap<String, ProjectVersion> = self
                .request_json(Method::POST, url.clone(), Some(&body), cancel.clone())
                .await?;
            for (key, value) in page {
                combined.insert(key.to_ascii_lowercase(), value);
            }
        }
        Ok(combined)
    }

    fn build_search_url(&self, query: &SearchQuery) -> Result<url::Url> {
        let mut url = self.endpoint_url(&["search"])?;
        {
            let mut pairs = url.query_pairs_mut();
            if let Some(text) = query
                .query
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                pairs.append_pair("query", text);
            }
            if let Some(facets_json) = query.build_facets_json() {
                pairs.append_pair("facets", &facets_json);
            }
            pairs.append_pair("index", query.index.as_str());
            pairs.append_pair("offset", &query.offset.to_string());
            pairs.append_pair("limit", &query.effective_limit().to_string());
        }
        Ok(url)
    }

    fn build_project_url(&self, id_or_slug: &str) -> Result<url::Url> {
        let safe_id = validate_path_token("project id or slug", id_or_slug)?;
        self.endpoint_url(&["project", safe_id])
    }

    fn build_project_versions_url(
        &self,
        id_or_slug: &str,
        filter: &ListVersionsQuery,
    ) -> Result<url::Url> {
        let safe_id = validate_path_token("project id or slug", id_or_slug)?;
        let mut url = self.endpoint_url(&["project", safe_id, "version"])?;
        let loaders = clean_tokens(&filter.loaders);
        let loaders_json = if loaders.is_empty() {
            None
        } else {
            Some(serde_json::to_string(&loaders).map_err(|err| api_err(None, &url, err))?)
        };
        let game_versions = clean_tokens(&filter.game_versions);
        let game_versions_json = if game_versions.is_empty() {
            None
        } else {
            Some(serde_json::to_string(&game_versions).map_err(|err| api_err(None, &url, err))?)
        };
        {
            let mut pairs = url.query_pairs_mut();
            if let Some(json) = &loaders_json {
                pairs.append_pair("loaders", json);
            }
            if let Some(json) = &game_versions_json {
                pairs.append_pair("game_versions", json);
            }
            if let Some(featured) = filter.featured {
                pairs.append_pair("featured", if featured { "true" } else { "false" });
            }
        }
        Ok(url)
    }

    fn retry_policy(&self) -> RetryPolicy {
        RetryPolicy {
            max_retries: self.config.max_retries,
            initial_backoff: self.config.initial_backoff,
            max_backoff: self.config.max_backoff,
            max_response_bytes: self.config.max_response_bytes,
            request_timeout: self.config.request_timeout,
        }
    }
}

#[cfg(test)]
#[path = "../../../tests/modrinth/client_unit.rs"]
mod tests;

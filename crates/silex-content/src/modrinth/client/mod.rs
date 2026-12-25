//! Modrinth v2 强类型 HTTP 客户端（含限流感知重试、取消与响应体上限）。

mod http;

use std::collections::HashMap;
use std::time::Duration;

use reqwest::{Method, StatusCode};
use serde::Serialize;
use serde::de::DeserializeOwned;
use tokio_util::sync::CancellationToken;
use url::Url;

use crate::error::{ContentError, Result};
pub(crate) use crate::modrinth::client::http::validate_path_token;
use crate::modrinth::client::http::{
    RetryPolicy, api_err, clean_tokens, normalize_hashes, request_json_optional,
    validate_hash_token,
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
}

impl Default for ModrinthClientConfig {
    fn default() -> Self {
        Self {
            base_url: DEFAULT_MODRINTH_API_BASE.to_owned(),
            max_retries: 3,
            initial_backoff: Duration::from_millis(250),
            max_backoff: Duration::from_secs(5),
            max_response_bytes: DEFAULT_MAX_RESPONSE_BYTES,
        }
    }
}

/// Modrinth v2 API 客户端。
///
/// 建议通过 `silex_core::net::build_http_client` 构建并注入共享 [`reqwest::Client`]，
/// 以复用统一的 `SilexLauncher/<ver>` `User-Agent`、超时与代理策略。
#[derive(Debug, Clone)]
pub struct ModrinthClient {
    client: reqwest::Client,
    config: ModrinthClientConfig,
}

impl ModrinthClient {
    /// 使用默认官方 API 基址与重试配置构造客户端。
    pub fn new(client: reqwest::Client) -> Self {
        Self::with_config(client, ModrinthClientConfig::default())
    }

    /// 使用自定义配置（如 `wiremock` 基址或重试参数）构造客户端。
    pub fn with_config(client: reqwest::Client, mut config: ModrinthClientConfig) -> Self {
        config.base_url = config.base_url.trim_end_matches('/').to_owned();
        Self { client, config }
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
        self.get_json(url, cancel).await
    }

    /// 查询单个项目详情（接受项目 ID 或 URL slug）。
    pub async fn get_project(
        &self,
        id_or_slug: &str,
        cancel: CancellationToken,
    ) -> Result<ProjectDetail> {
        let safe_id = validate_path_token("project id or slug", id_or_slug)?;
        let url = self.endpoint_url(&["project", safe_id])?;
        self.get_json(url, cancel).await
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
        self.get_json(url, cancel).await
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
        request_json_optional(
            &self.client,
            &self.retry_policy(),
            Method::GET,
            url,
            None::<&()>,
            cancel,
        )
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

    fn retry_policy(&self) -> RetryPolicy {
        RetryPolicy {
            max_retries: self.config.max_retries,
            initial_backoff: self.config.initial_backoff,
            max_backoff: self.config.max_backoff,
            max_response_bytes: self.config.max_response_bytes,
        }
    }

    /// 安全拼接 API 端点路径（逐段编码，杜绝注入）。
    fn endpoint_url(&self, segments: &[&str]) -> Result<Url> {
        let mut url =
            Url::parse(&self.config.base_url).map_err(|err| ContentError::ModrinthApi {
                status: None,
                url: self.config.base_url.clone(),
                detail: format!("invalid base url: {err}"),
            })?;
        {
            let mut path = url
                .path_segments_mut()
                .map_err(|()| ContentError::ModrinthApi {
                    status: None,
                    url: self.config.base_url.clone(),
                    detail: "base url cannot be a base".to_owned(),
                })?;
            path.pop_if_empty();
            for segment in segments {
                path.push(segment);
            }
        }
        Ok(url)
    }

    async fn get_json<T: DeserializeOwned>(
        &self,
        url: Url,
        cancel: CancellationToken,
    ) -> Result<T> {
        self.request_json(Method::GET, url, None::<&()>, cancel)
            .await
    }

    async fn request_json<T: DeserializeOwned, B: Serialize>(
        &self,
        method: Method,
        url: Url,
        body: Option<&B>,
        cancel: CancellationToken,
    ) -> Result<T> {
        request_json_optional(
            &self.client,
            &self.retry_policy(),
            method,
            url.clone(),
            body,
            cancel,
        )
        .await?
        .ok_or_else(|| ContentError::ModrinthApi {
            status: Some(StatusCode::NOT_FOUND.as_u16()),
            url: url.to_string(),
            detail: "resource not found".to_owned(),
        })
    }
}

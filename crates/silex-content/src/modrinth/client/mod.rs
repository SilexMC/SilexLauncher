//! Modrinth v2 强类型 HTTP 客户端（含限流感知重试、取消与响应体上限）。

mod http;

use std::collections::HashMap;
use std::fmt;
use std::sync::Arc;
use std::time::Duration;

use reqwest::{Method, StatusCode};
use serde::Serialize;
use serde::de::DeserializeOwned;
use silex_core::net::{MirrorProvider, ResourceKind};
use tokio_util::sync::CancellationToken;
use tracing::debug;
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
#[derive(Clone)]
pub struct ModrinthClient {
    client: reqwest::Client,
    config: ModrinthClientConfig,
    mirror_provider: Option<Arc<dyn MirrorProvider>>,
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
        self.request_json_optional(method, url.clone(), body, cancel)
            .await?
            .ok_or_else(|| ContentError::ModrinthApi {
                status: Some(StatusCode::NOT_FOUND.as_u16()),
                url: url.to_string(),
                detail: "resource not found".to_owned(),
            })
    }

    /// 发送 JSON 请求（GET 请求在配置镜像路由器时自动按候选顺序回退）。
    async fn request_json_optional<T: DeserializeOwned, B: Serialize>(
        &self,
        method: Method,
        url: Url,
        body: Option<&B>,
        cancel: CancellationToken,
    ) -> Result<Option<T>> {
        let candidates = self.resolve_candidate_urls(&method, &url);
        let policy = self.retry_policy();
        let total = candidates.len();

        for (idx, candidate) in candidates.into_iter().enumerate() {
            let has_next = idx + 1 < total;
            match request_json_optional(
                &self.client,
                &policy,
                method.clone(),
                candidate.clone(),
                body,
                cancel.clone(),
                has_next,
            )
            .await
            {
                Ok(Some(value)) => return Ok(Some(value)),
                Ok(None) if has_next => {
                    debug!(
                        url = %candidate,
                        "Modrinth API 镜像返回 404，回退至下一个候选地址"
                    );
                }
                Ok(None) => return Ok(None),
                Err(err) if err.is_cancelled() => return Err(err),
                Err(err) if has_next && should_fallback_on_error(&err) => {
                    debug!(
                        url = %candidate,
                        error = %err,
                        "Modrinth API 候选地址请求失败，回退至下一个候选地址"
                    );
                }
                Err(err) => return Err(err),
            }
        }

        Ok(None)
    }

    /// 为 GET 请求解析镜像候选 URL 列表（未配置镜像或非 GET 请求直接返回原 URL）。
    fn resolve_candidate_urls(&self, method: &Method, url: &Url) -> Vec<Url> {
        if *method != Method::GET {
            return vec![url.clone()];
        }
        let Some(mirror) = &self.mirror_provider else {
            return vec![url.clone()];
        };
        let Ok(raw_candidates) = mirror.resolve_candidates(ResourceKind::CommunityApi, url.as_str())
        else {
            return vec![url.clone()];
        };
        let parsed: Vec<Url> = raw_candidates
            .into_iter()
            .filter_map(|candidate| Url::parse(&candidate).ok())
            .collect();
        if parsed.is_empty() {
            vec![url.clone()]
        } else {
            parsed
        }
    }
}

/// 判断请求失败是否允许从当前镜像候选地址回退到下一个候选地址。
fn should_fallback_on_error(err: &ContentError) -> bool {
    match err {
        ContentError::ModrinthApi { status: None, .. } => true,
        ContentError::ModrinthApi {
            status: Some(code), ..
        } => *code >= 500 || *code == 408 || *code == 429,
        _ => false,
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod mirror_tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::Duration;

    use silex_core::net::{MirrorProvider, ResourceKind};
    use tokio_util::sync::CancellationToken;
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, Request, Respond, ResponseTemplate};

    use super::{ModrinthClient, ModrinthClientConfig};

    struct StaticMirror {
        candidates: Vec<String>,
    }

    impl MirrorProvider for StaticMirror {
        fn resolve_candidates(
            &self,
            kind: ResourceKind,
            _official_url: &str,
        ) -> silex_core::Result<Vec<String>> {
            assert_eq!(kind, ResourceKind::CommunityApi);
            Ok(self.candidates.clone())
        }
    }

    struct RetryOnce429 {
        calls: Arc<AtomicUsize>,
        body: String,
    }

    impl Respond for RetryOnce429 {
        fn respond(&self, _request: &Request) -> ResponseTemplate {
            let n = self.calls.fetch_add(1, Ordering::SeqCst);
            if n == 0 {
                ResponseTemplate::new(429).insert_header("Retry-After", "0")
            } else {
                ResponseTemplate::new(200).set_body_string(self.body.clone())
            }
        }
    }

    fn sample_project_json() -> String {
        r#"{"id":"AANobbMI","slug":"sodium","title":"Sodium","project_type":"mod"}"#.to_owned()
    }

    #[tokio::test]
    async fn falls_back_from_mirror_500_and_404_to_official() {
        let mirror_srv = MockServer::start().await;
        let official_srv = MockServer::start().await;

        Mock::given(method("GET"))
            .and(path("/v2/project/sodium"))
            .respond_with(ResponseTemplate::new(500))
            .mount(&mirror_srv)
            .await;

        Mock::given(method("GET"))
            .and(path("/v2/project/iris"))
            .respond_with(ResponseTemplate::new(404))
            .mount(&mirror_srv)
            .await;

        Mock::given(method("GET"))
            .and(path("/v2/project/sodium"))
            .respond_with(ResponseTemplate::new(200).set_body_string(sample_project_json()))
            .mount(&official_srv)
            .await;

        Mock::given(method("GET"))
            .and(path("/v2/project/iris"))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_string(r#"{"id":"YL57xq9U","slug":"iris","title":"Iris","project_type":"mod"}"#),
            )
            .mount(&official_srv)
            .await;

        let config = ModrinthClientConfig {
            base_url: format!("{}/v2", official_srv.uri()),
            max_retries: 2,
            initial_backoff: Duration::from_millis(10),
            max_backoff: Duration::from_millis(50),
            ..ModrinthClientConfig::default()
        };

        // 500 fallback
        let client_500 = ModrinthClient::with_config(reqwest::Client::new(), config.clone())
            .with_mirror_provider(Arc::new(StaticMirror {
                candidates: vec![
                    format!("{}/v2/project/sodium", mirror_srv.uri()),
                    format!("{}/v2/project/sodium", official_srv.uri()),
                ],
            }));
        let sodium = client_500
            .get_project("sodium", CancellationToken::new())
            .await
            .unwrap();
        assert_eq!(sodium.slug, "sodium");

        // 404-on-mirror fallback
        let client_404 = ModrinthClient::with_config(reqwest::Client::new(), config)
            .with_mirror_provider(Arc::new(StaticMirror {
                candidates: vec![
                    format!("{}/v2/project/iris", mirror_srv.uri()),
                    format!("{}/v2/project/iris", official_srv.uri()),
                ],
            }));
        let iris = client_404
            .get_project("iris", CancellationToken::new())
            .await
            .unwrap();
        assert_eq!(iris.slug, "iris");
    }

    #[tokio::test]
    async fn preserves_429_retry_on_mirror() {
        let mirror_srv = MockServer::start().await;
        let official_srv = MockServer::start().await;
        let calls = Arc::new(AtomicUsize::new(0));

        Mock::given(method("GET"))
            .and(path("/v2/project/sodium"))
            .respond_with(RetryOnce429 {
                calls: Arc::clone(&calls),
                body: sample_project_json(),
            })
            .mount(&mirror_srv)
            .await;

        let config = ModrinthClientConfig {
            base_url: format!("{}/v2", official_srv.uri()),
            max_retries: 2,
            initial_backoff: Duration::from_millis(10),
            max_backoff: Duration::from_millis(50),
            ..ModrinthClientConfig::default()
        };
        let client = ModrinthClient::with_config(reqwest::Client::new(), config)
            .with_mirror_provider(Arc::new(StaticMirror {
                candidates: vec![
                    format!("{}/v2/project/sodium", mirror_srv.uri()),
                    format!("{}/v2/project/sodium", official_srv.uri()),
                ],
            }));

        let sodium = client
            .get_project("sodium", CancellationToken::new())
            .await
            .unwrap();
        assert_eq!(sodium.slug, "sodium");
        assert_eq!(calls.load(Ordering::SeqCst), 2);
    }
}

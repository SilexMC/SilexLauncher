//! Modrinth v2 API 请求分发、端点拼接与镜像候选回退逻辑。

use reqwest::{Method, StatusCode};
use serde::Serialize;
use serde::de::DeserializeOwned;
use silex_core::net::ResourceKind;
use tokio_util::sync::CancellationToken;
use tracing::debug;
use url::Url;

use crate::error::{ContentError, Result};
use crate::modrinth::client::ModrinthClient;
use crate::modrinth::client::http::request_json_optional;

impl ModrinthClient {
    /// 安全拼接 API 端点路径（逐段编码，杜绝注入）。
    pub(super) fn endpoint_url(&self, segments: &[&str]) -> Result<Url> {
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

    pub(super) async fn get_json<T: DeserializeOwned>(
        &self,
        url: Url,
        cancel: CancellationToken,
    ) -> Result<T> {
        self.request_json(Method::GET, url, None::<&()>, cancel)
            .await
    }

    pub(super) async fn request_json<T: DeserializeOwned, B: Serialize>(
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
    pub(super) async fn request_json_optional<T: DeserializeOwned, B: Serialize>(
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
        let Ok(raw_candidates) =
            mirror.resolve_candidates(ResourceKind::CommunityApi, url.as_str())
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

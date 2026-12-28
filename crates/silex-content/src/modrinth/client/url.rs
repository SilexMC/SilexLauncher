//! Modrinth v2 客户端请求 URL 构造辅助函数。

use crate::error::Result;
use crate::modrinth::client::ModrinthClient;
use crate::modrinth::client::http::{api_err, clean_tokens, validate_path_token};
use crate::modrinth::model::{ListVersionsQuery, SearchQuery};

impl ModrinthClient {
    /// 构造 `/search` 查询请求地址。
    pub(super) fn build_search_url(&self, query: &SearchQuery) -> Result<url::Url> {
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

    /// 构造 `/project/{id}` 查询请求地址。
    pub(super) fn build_project_url(&self, id_or_slug: &str) -> Result<url::Url> {
        let safe_id = validate_path_token("project id or slug", id_or_slug)?;
        self.endpoint_url(&["project", safe_id])
    }

    /// 构造 `/project/{id}/version` 版本列表请求地址。
    pub(super) fn build_project_versions_url(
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
            if let Some(include_changelog) = filter.include_changelog {
                pairs.append_pair(
                    "include_changelog",
                    if include_changelog { "true" } else { "false" },
                );
            }
        }
        Ok(url)
    }
}

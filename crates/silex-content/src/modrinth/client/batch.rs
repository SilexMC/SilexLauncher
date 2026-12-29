//! Modrinth v2 批量项目、批量版本与批量文件哈希查询端点实现。

use std::collections::HashMap;

use reqwest::Method;
use serde::Serialize;
use tokio_util::sync::CancellationToken;

use crate::error::Result;
use crate::modrinth::client::ModrinthClient;
use crate::modrinth::client::http::{api_err, clean_tokens, normalize_hashes};
use crate::modrinth::model::{
    HashAlgorithmKind, LatestVersionsRequest, ProjectDetail, ProjectVersion,
};

/// 单次批量哈希/ID 请求分批上限。
const BATCH_CHUNK_SIZE: usize = 256;

impl ModrinthClient {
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
    pub(crate) async fn get_latest_versions_by_hashes(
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
}

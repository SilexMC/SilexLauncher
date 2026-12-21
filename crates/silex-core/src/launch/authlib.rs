//! `authlib-injector` 自动获取、SHA-256 完整性校验、本地缓存与 JVM 注入参数构造。

use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use tokio_util::sync::CancellationToken;
use tracing::warn;
use url::Url;

use crate::auth::{AccountKind, AccountSummary};
use crate::error::{CoreError, Result};
use crate::net::{
    DownloadTask, Downloader, DownloaderConfig, ExpectedHash, MirrorProvider, ProgressCallback,
    ResourceKind,
};

/// `authlib-injector` 官方最新版本元数据地址。
pub const AUTHLIB_INJECTOR_LATEST_URL: &str =
    "https://authlib-injector.yushi.moe/artifact/latest.json";

/// 本地缓存目录中统一使用的 `authlib-injector` JAR 文件名。
pub const AUTHLIB_INJECTOR_JAR_FILENAME: &str = "authlib-injector.jar";

/// `authlib-injector` `latest.json` 中的摘要集合。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuthlibInjectorChecksums {
    /// 目标 JAR 文件的 SHA-256 十六进制摘要。
    pub sha256: String,
}

/// `authlib-injector` 构建产物元数据（对应 `artifact/latest.json`）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuthlibInjectorArtifact {
    /// 构建编号（如 `55`）。
    pub build_number: u64,
    /// 语义化版本号（如 `1.2.5`）。
    pub version: String,
    /// 官方 JAR 下载地址。
    pub download_url: String,
    /// 官方发布的摘要校验信息。
    pub checksums: AuthlibInjectorChecksums,
}

impl AuthlibInjectorArtifact {
    /// 从 JSON 字符串解析并校验 `authlib-injector` 元数据。
    ///
    /// 强制校验 `download_url` 为合法 HTTP(S) URL 且 `checksums.sha256` 为 64 位十六进制串，
    /// 防止损坏或恶意响应绕过完整性校验。
    pub fn from_json_str(raw: &str) -> Result<Self> {
        let mut artifact: Self =
            serde_json::from_str(raw).map_err(|err| CoreError::InvalidMetadata {
                detail: format!("failed to parse authlib-injector latest.json: {err}"),
            })?;
        artifact.validate()?;
        Ok(artifact)
    }

    /// 校验并规范化产物元数据字段。
    pub fn validate(&mut self) -> Result<()> {
        let parsed =
            Url::parse(self.download_url.trim()).map_err(|err| CoreError::InvalidMetadata {
                detail: format!(
                    "invalid authlib-injector download_url '{}': {err}",
                    self.download_url
                ),
            })?;
        if !matches!(parsed.scheme(), "http" | "https") {
            return Err(CoreError::InvalidMetadata {
                detail: format!(
                    "unsupported authlib-injector download_url scheme '{}'",
                    parsed.scheme()
                ),
            });
        }

        let normalized_sha256 = self.checksums.sha256.trim().to_ascii_lowercase();
        if normalized_sha256.len() != 64
            || !normalized_sha256.bytes().all(|b| b.is_ascii_hexdigit())
        {
            return Err(CoreError::InvalidMetadata {
                detail: format!(
                    "invalid authlib-injector sha256 checksum '{}'",
                    self.checksums.sha256
                ),
            });
        }

        self.download_url = parsed.to_string();
        self.checksums.sha256 = normalized_sha256;
        Ok(())
    }
}

/// 完成本地准备并经过 SHA-256 校验的 `authlib-injector` 缓存结果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreparedAuthlibInjector {
    /// 本地已校验的 `authlib-injector.jar` 路径。
    pub jar_path: PathBuf,
    /// 对应的远端构建元数据。
    pub artifact: AuthlibInjectorArtifact,
    /// 本次是否执行了网络下载（`false` 表示直接命中本地 SHA-256 一致缓存）。
    pub downloaded: bool,
}

/// `authlib-injector` 启动注入配置。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuthlibInjectorSpec {
    /// 本地已校验的 `authlib-injector.jar` 路径。
    pub jar_path: PathBuf,
    /// 经 ALI 探测规范化后的 Yggdrasil API 根地址。
    pub api_root: String,
    /// `mc-authkit` 生成的原始元数据 Base64 字符串（用于跳过游戏启动期联网探测）。
    pub prefetched_base64: Option<String>,
}

impl AuthlibInjectorSpec {
    /// 从账号摘要构造 `authlib-injector` 注入配置；非 Yggdrasil 账号返回 `None`。
    #[must_use]
    pub fn from_account(account: &AccountSummary, jar_path: PathBuf) -> Option<Self> {
        match &account.kind {
            AccountKind::Yggdrasil {
                api_root,
                prefetched_base64,
            } => Some(Self {
                jar_path,
                api_root: api_root.clone(),
                prefetched_base64: prefetched_base64.clone(),
            }),
            AccountKind::Microsoft | AccountKind::Offline => None,
        }
    }

    /// 生成需前置拼接到 JVM 参数列表中的注入参数。
    #[must_use]
    pub fn to_jvm_args(&self) -> Vec<String> {
        let mut args = vec![format!(
            "-javaagent:{}={}",
            self.jar_path.display(),
            self.api_root
        )];
        if let Some(prefetched) = &self.prefetched_base64
            && !prefetched.is_empty()
        {
            args.push(format!(
                "-Dauthlibinjector.yggdrasil.prefetched={prefetched}"
            ));
        }
        args
    }
}

/// 经由 [`MirrorProvider`] 拉取官方/镜像源的 `authlib-injector` 最新版本元数据。
pub async fn fetch_latest_artifact(
    client: &reqwest::Client,
    mirror: &dyn MirrorProvider,
) -> Result<AuthlibInjectorArtifact> {
    fetch_latest_artifact_from_url(client, mirror, AUTHLIB_INJECTOR_LATEST_URL).await
}

/// 从指定元数据地址经由 [`MirrorProvider`] 拉取并自动回退解析 `authlib-injector` `latest.json`。
pub async fn fetch_latest_artifact_from_url(
    client: &reqwest::Client,
    mirror: &dyn MirrorProvider,
    official_latest_url: &str,
) -> Result<AuthlibInjectorArtifact> {
    let candidates =
        mirror.resolve_candidates(ResourceKind::AuthlibInjector, official_latest_url)?;
    if candidates.is_empty() {
        return Err(CoreError::InvalidConfig {
            detail: format!("mirror provider returned no candidates for '{official_latest_url}'"),
        });
    }

    let mut last_error = String::new();
    for candidate in &candidates {
        match fetch_single_artifact_candidate(client, candidate).await {
            Ok(artifact) => return Ok(artifact),
            Err(detail) => {
                warn!(url = %candidate, error = %detail, "authlib-injector 元数据候选源失败，准备回退");
                last_error = detail;
            }
        }
    }

    Err(CoreError::Mirror {
        url: official_latest_url.to_owned(),
        detail: last_error,
    })
}

/// 确保本地缓存目录中存在最新且通过 SHA-256 校验的 `authlib-injector.jar`。
///
/// - 经由 [`MirrorProvider`] 拉取 `latest.json`（镜像失败自动回退官方源）；
/// - 经由 [`Downloader`] 下载并做强制 SHA-256 校验（本地已存在且摘要一致时直接跳过）；
/// - 下载使用 `.part` 原子替换，校验失败自动回退并在失败时清理残留文件。
pub async fn ensure_authlib_injector_jar(
    cache_dir: &Path,
    client: reqwest::Client,
    mirror: Arc<dyn MirrorProvider>,
    downloader_config: DownloaderConfig,
    cancel: CancellationToken,
    progress: Option<ProgressCallback>,
) -> Result<PreparedAuthlibInjector> {
    ensure_authlib_injector_jar_from_url(
        cache_dir,
        AUTHLIB_INJECTOR_LATEST_URL,
        client,
        mirror,
        downloader_config,
        cancel,
        progress,
    )
    .await
}

/// 从指定 `latest.json` 地址确保本地缓存目录中存在已通过 SHA-256 校验的 `authlib-injector.jar`。
pub async fn ensure_authlib_injector_jar_from_url(
    cache_dir: &Path,
    official_latest_url: &str,
    client: reqwest::Client,
    mirror: Arc<dyn MirrorProvider>,
    downloader_config: DownloaderConfig,
    cancel: CancellationToken,
    progress: Option<ProgressCallback>,
) -> Result<PreparedAuthlibInjector> {
    if cancel.is_cancelled() {
        return Err(CoreError::Cancelled);
    }

    let artifact =
        fetch_latest_artifact_from_url(&client, mirror.as_ref(), official_latest_url).await?;
    let jar_path = cache_dir.join(AUTHLIB_INJECTOR_JAR_FILENAME);

    let task = DownloadTask {
        kind: ResourceKind::AuthlibInjector,
        official_url: artifact.download_url.clone(),
        destination: jar_path.clone(),
        expected_size: None,
        expected_hash: Some(ExpectedHash::sha256(artifact.checksums.sha256.clone())),
    };

    let downloader = Downloader::new(client, mirror, downloader_config)?;
    let outcome = downloader.download_file(&task, cancel, progress).await?;

    Ok(PreparedAuthlibInjector {
        jar_path,
        artifact,
        downloaded: !outcome.skipped,
    })
}

async fn fetch_single_artifact_candidate(
    client: &reqwest::Client,
    url: &str,
) -> std::result::Result<AuthlibInjectorArtifact, String> {
    let response = client
        .get(url)
        .send()
        .await
        .map_err(|err| format!("request failed: {err}"))?;
    let status = response.status();
    if !status.is_success() {
        return Err(format!("http status {status}"));
    }
    let body = response
        .text()
        .await
        .map_err(|err| format!("failed to read response body: {err}"))?;
    AuthlibInjectorArtifact::from_json_str(&body).map_err(|err| err.to_string())
}

#[cfg(test)]
mod tests {
    use uuid::Uuid;

    use super::*;

    #[test]
    fn builds_authlib_injector_jvm_args() {
        let spec = AuthlibInjectorSpec {
            jar_path: PathBuf::from("tools/authlib-injector.jar"),
            api_root: "https://littleskin.cn/api/yggdrasil/".to_owned(),
            prefetched_base64: Some("eyJtZXRhIjp7fX0=".to_owned()),
        };

        let args = spec.to_jvm_args();
        assert_eq!(args.len(), 2);
        assert!(args[0].starts_with("-javaagent:"));
        assert!(args[0].ends_with("=https://littleskin.cn/api/yggdrasil/"));
        assert_eq!(
            args[1],
            "-Dauthlibinjector.yggdrasil.prefetched=eyJtZXRhIjp7fX0="
        );
    }

    #[test]
    fn spec_from_account_only_matches_yggdrasil() {
        let ygg = AccountSummary {
            record_id: Uuid::new_v4(),
            username: "SkinPlayer".to_owned(),
            profile_uuid: Uuid::new_v4(),
            kind: AccountKind::Yggdrasil {
                api_root: "https://skin.example.invalid/api/yggdrasil/".to_owned(),
                prefetched_base64: Some("e30=".to_owned()),
            },
            skin_url: None,
            token_expires_at: None,
        };
        let spec = AuthlibInjectorSpec::from_account(&ygg, PathBuf::from("ai.jar"));
        assert!(spec.is_some());
        if let Some(spec) = spec {
            assert_eq!(
                spec.to_jvm_args(),
                vec![
                    "-javaagent:ai.jar=https://skin.example.invalid/api/yggdrasil/",
                    "-Dauthlibinjector.yggdrasil.prefetched=e30=",
                ]
            );
        }

        let offline = AccountSummary {
            record_id: Uuid::new_v4(),
            username: "Steve".to_owned(),
            profile_uuid: Uuid::new_v4(),
            kind: AccountKind::Offline,
            skin_url: None,
            token_expires_at: None,
        };
        assert!(AuthlibInjectorSpec::from_account(&offline, PathBuf::from("ai.jar")).is_none());
    }

    #[test]
    fn artifact_parser_rejects_invalid_sha256() {
        let bad_json = r#"{
            "build_number": 55,
            "version": "1.2.5",
            "download_url": "https://authlib-injector.yushi.moe/artifact/55/authlib-injector-1.2.5.jar",
            "checksums": { "sha256": "not-a-valid-sha256" }
        }"#;
        let err = AuthlibInjectorArtifact::from_json_str(bad_json);
        assert!(matches!(err, Err(CoreError::InvalidMetadata { .. })));
    }
}

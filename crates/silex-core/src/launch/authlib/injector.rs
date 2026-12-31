//! `authlib-injector` 自动获取、SHA-256 校验、离线缓存回退与 JVM 注入参数构造。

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
    ResourceKind, fetch_text_with_mirror,
};

use super::cache::{load_cached_fallback, persist_sidecar};

/// `authlib-injector` 官方最新版本元数据地址。
pub const AUTHLIB_INJECTOR_LATEST_URL: &str =
    "https://authlib-injector.yushi.moe/artifact/latest.json";

/// 本地缓存目录中统一使用的 `authlib-injector` JAR 文件名。
pub const AUTHLIB_INJECTOR_JAR_FILENAME: &str = "authlib-injector.jar";

/// 本地缓存目录中可选的 `authlib-injector` 元数据侧车文件名。
pub const AUTHLIB_INJECTOR_META_FILENAME: &str = "authlib-injector.meta.json";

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
    /// 对应的远端或离线回退构建元数据。
    pub artifact: AuthlibInjectorArtifact,
    /// 本次是否执行了网络下载（`false` 表示命中缓存或离线回退）。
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

/// 仅返回单一候选 URL 的内部镜像适配器，复用公共 `fetch_text_with_mirror`。
struct SingleUrlMirror<'a>(&'a str);

impl MirrorProvider for SingleUrlMirror<'_> {
    fn resolve_candidates(&self, _kind: ResourceKind, _official_url: &str) -> Result<Vec<String>> {
        Ok(vec![self.0.to_owned()])
    }
}

/// 经由 [`MirrorProvider`] 拉取官方/镜像源的 `authlib-injector` 最新版本元数据。
pub async fn fetch_latest_artifact(
    client: &reqwest::Client,
    mirror: &dyn MirrorProvider,
) -> Result<AuthlibInjectorArtifact> {
    fetch_latest_artifact_with_cancel(client, mirror, &CancellationToken::new()).await
}

/// 支持取消令牌的 `authlib-injector` 官方/镜像源最新版本元数据拉取。
pub async fn fetch_latest_artifact_with_cancel(
    client: &reqwest::Client,
    mirror: &dyn MirrorProvider,
    cancel: &CancellationToken,
) -> Result<AuthlibInjectorArtifact> {
    fetch_latest_artifact_from_url_with_cancel(client, mirror, AUTHLIB_INJECTOR_LATEST_URL, cancel)
        .await
}

/// 从指定元数据地址经由 [`MirrorProvider`] 拉取并自动回退解析 `authlib-injector` `latest.json`。
pub async fn fetch_latest_artifact_from_url(
    client: &reqwest::Client,
    mirror: &dyn MirrorProvider,
    official_latest_url: &str,
) -> Result<AuthlibInjectorArtifact> {
    fetch_latest_artifact_from_url_with_cancel(
        client,
        mirror,
        official_latest_url,
        &CancellationToken::new(),
    )
    .await
}

/// 从指定元数据地址支持取消令牌与 16 MiB 大小限制的 `latest.json` 拉取与自动回退解析。
pub async fn fetch_latest_artifact_from_url_with_cancel(
    client: &reqwest::Client,
    mirror: &dyn MirrorProvider,
    official_latest_url: &str,
    cancel: &CancellationToken,
) -> Result<AuthlibInjectorArtifact> {
    if cancel.is_cancelled() {
        return Err(CoreError::Cancelled);
    }

    let candidates =
        mirror.resolve_candidates(ResourceKind::AuthlibInjector, official_latest_url)?;
    if candidates.is_empty() {
        return Err(CoreError::InvalidConfig {
            detail: format!("mirror provider returned no candidates for '{official_latest_url}'"),
        });
    }

    let mut last_error = String::new();
    for candidate in &candidates {
        if cancel.is_cancelled() {
            return Err(CoreError::Cancelled);
        }
        let body = match fetch_text_with_mirror(
            client,
            &SingleUrlMirror(candidate),
            ResourceKind::AuthlibInjector,
            candidate,
            cancel,
        )
        .await
        {
            Ok(text) => text,
            Err(CoreError::Cancelled) => return Err(CoreError::Cancelled),
            Err(err) => {
                last_error = err.to_string();
                warn!(url = %candidate, error = %last_error, "authlib-injector 元数据候选源失败，准备回退");
                continue;
            }
        };

        match AuthlibInjectorArtifact::from_json_str(&body) {
            Ok(artifact) => return Ok(artifact),
            Err(err) => {
                last_error = err.to_string();
                warn!(url = %candidate, error = %last_error, "authlib-injector 元数据解析或校验失败，准备回退");
            }
        }
    }

    Err(CoreError::Mirror {
        url: official_latest_url.to_owned(),
        detail: last_error,
    })
}

/// 确保本地缓存目录中存在最新且通过 SHA-256 校验的 `authlib-injector.jar`。
pub async fn ensure_authlib_injector_jar(
    cache_dir: &Path,
    client: reqwest::Client,
    mirror: Arc<dyn MirrorProvider>,
    downloader_config: DownloaderConfig,
    cancel: CancellationToken,
    progress: Option<ProgressCallback>,
) -> Result<PreparedAuthlibInjector> {
    ensure_authlib_injector_jar_from_url(AuthlibInjectorRequest {
        cache_dir,
        official_latest_url: AUTHLIB_INJECTOR_LATEST_URL,
        client,
        mirror,
        downloader_config,
        cancel,
        progress,
    })
    .await
}

/// 获取并校验 `authlib-injector.jar` 所需的完整请求参数。
pub struct AuthlibInjectorRequest<'a> {
    /// 本地缓存目录。
    pub cache_dir: &'a Path,
    /// `latest.json` 官方元数据地址。
    pub official_latest_url: &'a str,
    /// HTTP 客户端。
    pub client: reqwest::Client,
    /// 镜像源提供方。
    pub mirror: Arc<dyn MirrorProvider>,
    /// 下载器配置。
    pub downloader_config: DownloaderConfig,
    /// 取消令牌。
    pub cancel: CancellationToken,
    /// 可选下载进度回调。
    pub progress: Option<ProgressCallback>,
}

/// 从指定 `latest.json` 地址确保本地缓存目录中存在已校验的 `authlib-injector.jar`（支持离线缓存回退）。
pub async fn ensure_authlib_injector_jar_from_url(
    req: AuthlibInjectorRequest<'_>,
) -> Result<PreparedAuthlibInjector> {
    let AuthlibInjectorRequest {
        cache_dir,
        official_latest_url,
        client,
        mirror,
        downloader_config,
        cancel,
        progress,
    } = req;
    if cancel.is_cancelled() {
        return Err(CoreError::Cancelled);
    }

    let artifact = match fetch_latest_artifact_from_url_with_cancel(
        &client,
        mirror.as_ref(),
        official_latest_url,
        &cancel,
    )
    .await
    {
        Ok(artifact) => artifact,
        Err(CoreError::Cancelled) => return Err(CoreError::Cancelled),
        Err(remote_err) => {
            if cancel.is_cancelled() {
                return Err(CoreError::Cancelled);
            }
            if let Some(prepared) = load_cached_fallback(cache_dir, official_latest_url).await {
                warn!(
                    path = %prepared.jar_path.display(),
                    version = %prepared.artifact.version,
                    error = %remote_err,
                    "authlib-injector 远端元数据获取失败，已回退使用本地校验缓存"
                );
                return Ok(prepared);
            }
            return Err(remote_err);
        }
    };

    let jar_path = cache_dir.join(AUTHLIB_INJECTOR_JAR_FILENAME);
    let task = DownloadTask {
        kind: ResourceKind::AuthlibInjector,
        official_url: artifact.download_url.clone(),
        destination: jar_path,
        expected_size: None,
        expected_hash: Some(ExpectedHash::sha256(&artifact.checksums.sha256)),
    };

    let downloader = Downloader::new(client, mirror, downloader_config)?;
    let outcome = downloader.download_file(&task, cancel, progress).await?;

    let meta_path = cache_dir.join(AUTHLIB_INJECTOR_META_FILENAME);
    match serde_json::to_string(&artifact) {
        Ok(json) => {
            if let Err(err) =
                tokio::task::spawn_blocking(move || persist_sidecar(&meta_path, &json)).await
            {
                warn!(error = %err, "持久化 authlib-injector 侧车元数据任务失败");
            }
        }
        Err(err) => {
            warn!(error = %err, "序列化 authlib-injector 侧车元数据失败");
        }
    }

    Ok(PreparedAuthlibInjector {
        jar_path: task.destination,
        artifact,
        downloaded: !outcome.skipped,
    })
}

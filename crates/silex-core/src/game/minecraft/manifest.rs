//! Mojang `version_manifest_v2.json` 版本总清单解析、筛选、镜像拉取与本地缓存。

use std::fs;
use std::path::Path;

use serde::{Deserialize, Serialize};
use tokio_util::sync::CancellationToken;

use crate::error::{CoreError, Result};
use crate::platform::fs::write_text_atomic;
use crate::platform::net::fetch_text_with_mirror;
use crate::platform::net::{MirrorProvider, ResourceKind};

/// Mojang 官方 `version_manifest_v2.json` 地址。
pub const VERSION_MANIFEST_V2_URL: &str =
    "https://piston-meta.mojang.com/mc/game/version_manifest_v2.json";

/// Minecraft 版本发布类型。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VersionType {
    /// 正式版（`release`）。
    Release,
    /// 快照版（`snapshot`）。
    Snapshot,
    /// 远古 Beta 版（`old_beta`）。
    OldBeta,
    /// 远古 Alpha 版（`old_alpha`）。
    OldAlpha,
    /// 未知或未来扩展的版本类型（向前兼容兜底）。
    #[serde(other)]
    Unknown,
}

/// 版本总清单中的最新正式版与最新快照标识。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LatestVersions {
    /// 最新正式版 ID。
    pub release: String,
    /// 最新快照版 ID。
    pub snapshot: String,
}

/// 版本总清单中的单个版本索引条目。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VersionEntry {
    /// 版本唯一 ID（如 `1.21.4`、`1.8.9`）。
    pub id: String,
    /// 版本发布类型。
    #[serde(rename = "type")]
    pub version_type: VersionType,
    /// 单版本元数据 `<version>.json` 的官方下载地址。
    pub url: String,
    /// 清单条目最后更新时间（ISO 8601 字符串）。
    pub time: String,
    /// 版本正式发布时间（ISO 8601 字符串）。
    #[serde(rename = "releaseTime")]
    pub release_time: String,
    /// 单版本元数据 JSON 的预期 SHA-1 摘要（部分旧清单或镜像可能缺失）。
    #[serde(default)]
    pub sha1: Option<String>,
    /// Mojang 合规等级字段（可选）。
    #[serde(rename = "complianceLevel", default)]
    pub compliance_level: Option<u32>,
}

/// Mojang `version_manifest_v2.json` 完整数据模型。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VersionManifest {
    /// 最新正式版与快照版本号。
    pub latest: LatestVersions,
    /// 按发布时间排列的全部版本条目。
    pub versions: Vec<VersionEntry>,
}

impl VersionManifest {
    /// 从 JSON 字符串反序列化版本总清单。
    pub fn from_json_str(raw: &str) -> Result<Self> {
        serde_json::from_str(raw).map_err(|err| CoreError::InvalidMetadata {
            detail: format!("failed to parse version_manifest_v2 json: {err}"),
        })
    }

    /// 将版本总清单序列化为紧凑 JSON 字符串。
    pub fn to_json_string(&self) -> Result<String> {
        serde_json::to_string(self).map_err(|err| CoreError::InvalidMetadata {
            detail: format!("failed to serialize version_manifest_v2 json: {err}"),
        })
    }

    /// 按单个版本类型筛选版本条目。
    pub fn filter_by_type(&self, version_type: VersionType) -> Vec<&VersionEntry> {
        self.versions
            .iter()
            .filter(|entry| entry.version_type == version_type)
            .collect()
    }

    /// 按多个允许的版本类型筛选版本条目，保持原有顺序。
    pub fn filter_by_types(&self, allowed: &[VersionType]) -> Vec<&VersionEntry> {
        self.versions
            .iter()
            .filter(|entry| allowed.contains(&entry.version_type))
            .collect()
    }

    /// 按版本 ID 精确查找版本条目。
    pub fn find_version(&self, id: &str) -> Option<&VersionEntry> {
        self.versions.iter().find(|entry| entry.id == id)
    }

    /// 从本地缓存文件读取并解析版本总清单。
    pub fn load_from_file(path: &Path) -> Result<Self> {
        let raw = fs::read_to_string(path).map_err(|source| io_err(path, source))?;
        Self::from_json_str(&raw)
    }

    /// 以原子临时文件替换方式将版本总清单写入本地缓存文件。
    pub fn save_to_file(&self, path: &Path) -> Result<()> {
        let content = self.to_json_string()?;
        write_text_atomic(path, &content)
    }
}

/// 包装单一候选 URL 的内部镜像路由器，复用 [`fetch_text_with_mirror`] 的上限与取消保护。
struct SingleUrlMirror<'a>(&'a str);

impl MirrorProvider for SingleUrlMirror<'_> {
    fn resolve_candidates(&self, _kind: ResourceKind, _official_url: &str) -> Result<Vec<String>> {
        Ok(vec![self.0.to_owned()])
    }
}

/// 经 [`MirrorProvider`] 按候选源依次抓取远程文本并执行解析，抓取或解析失败时自动回退下一候选源。
pub(crate) async fn fetch_parsed_with_mirror<T, F>(
    client: &reqwest::Client,
    mirror: &dyn MirrorProvider,
    kind: ResourceKind,
    official_url: &str,
    cancel: &CancellationToken,
    parse: F,
) -> Result<T>
where
    F: Fn(&str) -> Result<T>,
{
    if cancel.is_cancelled() {
        return Err(CoreError::Cancelled);
    }

    let candidates = mirror.resolve_candidates(kind, official_url)?;
    if candidates.is_empty() {
        return Err(CoreError::Mirror {
            url: official_url.to_owned(),
            detail: "mirror provider returned no candidate urls".to_owned(),
        });
    }

    let mut last_url = official_url.to_owned();
    let mut last_detail = String::new();

    for candidate in candidates {
        if cancel.is_cancelled() {
            return Err(CoreError::Cancelled);
        }
        last_url = candidate.clone();
        let single_mirror = SingleUrlMirror(&candidate);
        let body =
            match fetch_text_with_mirror(client, &single_mirror, kind, &candidate, cancel).await {
                Ok(text) => text,
                Err(CoreError::Cancelled) => return Err(CoreError::Cancelled),
                Err(err) => {
                    last_detail = err.to_string();
                    continue;
                }
            };

        match parse(&body) {
            Ok(value) => return Ok(value),
            Err(err) => {
                last_detail = err.to_string();
            }
        }
    }

    Err(CoreError::Mirror {
        url: last_url,
        detail: last_detail,
    })
}

/// 通过 [`MirrorProvider`] 从 Mojang 官方/镜像源拉取 `version_manifest_v2.json`。
pub async fn fetch_version_manifest(
    client: &reqwest::Client,
    mirror: &dyn MirrorProvider,
) -> Result<VersionManifest> {
    fetch_version_manifest_with_cancel(client, mirror, &CancellationToken::new()).await
}

/// 支持取消信号的 [`fetch_version_manifest`] 变体。
pub async fn fetch_version_manifest_with_cancel(
    client: &reqwest::Client,
    mirror: &dyn MirrorProvider,
    cancel: &CancellationToken,
) -> Result<VersionManifest> {
    fetch_version_manifest_from_url_with_cancel(client, mirror, VERSION_MANIFEST_V2_URL, cancel)
        .await
}

/// 从指定的官方清单 URL 经由 [`MirrorProvider`] 拉取并自动回退解析 `version_manifest_v2.json`。
pub async fn fetch_version_manifest_from_url(
    client: &reqwest::Client,
    mirror: &dyn MirrorProvider,
    official_url: &str,
) -> Result<VersionManifest> {
    fetch_version_manifest_from_url_with_cancel(
        client,
        mirror,
        official_url,
        &CancellationToken::new(),
    )
    .await
}

/// 支持取消信号的 [`fetch_version_manifest_from_url`] 变体。
pub async fn fetch_version_manifest_from_url_with_cancel(
    client: &reqwest::Client,
    mirror: &dyn MirrorProvider,
    official_url: &str,
    cancel: &CancellationToken,
) -> Result<VersionManifest> {
    fetch_parsed_with_mirror(
        client,
        mirror,
        ResourceKind::VersionMetadata,
        official_url,
        cancel,
        VersionManifest::from_json_str,
    )
    .await
}

/// 优先联网拉取版本总清单并刷新本地缓存；若网络不可用且本地缓存存在，则回退读取缓存。
pub async fn fetch_version_manifest_with_cache(
    client: &reqwest::Client,
    mirror: &dyn MirrorProvider,
    official_url: &str,
    cache_path: &Path,
) -> Result<VersionManifest> {
    fetch_version_manifest_with_cache_and_cancel(
        client,
        mirror,
        official_url,
        cache_path,
        &CancellationToken::new(),
    )
    .await
}

/// 支持取消信号的 [`fetch_version_manifest_with_cache`] 变体（取消时不回退缓存）。
pub async fn fetch_version_manifest_with_cache_and_cancel(
    client: &reqwest::Client,
    mirror: &dyn MirrorProvider,
    official_url: &str,
    cache_path: &Path,
    cancel: &CancellationToken,
) -> Result<VersionManifest> {
    match fetch_version_manifest_from_url_with_cancel(client, mirror, official_url, cancel).await {
        Ok(manifest) => {
            let saved = manifest.clone();
            let target = cache_path.to_path_buf();
            tokio::task::spawn_blocking(move || saved.save_to_file(&target))
                .await
                .map_err(|err| join_io_err(cache_path, err))??;
            Ok(manifest)
        }
        Err(CoreError::Cancelled) => Err(CoreError::Cancelled),
        Err(remote_err) => {
            let target = cache_path.to_path_buf();
            let cached = tokio::task::spawn_blocking(move || {
                if target.is_file() {
                    Some(VersionManifest::load_from_file(&target))
                } else {
                    None
                }
            })
            .await
            .map_err(|err| join_io_err(cache_path, err))?;
            match cached {
                Some(result) => result,
                None => Err(remote_err),
            }
        }
    }
}

/// 包装路径相关的标准 I/O 错误。
fn io_err(path: &Path, source: std::io::Error) -> CoreError {
    CoreError::Io {
        path: path.to_path_buf(),
        source,
    }
}

/// 将阻塞任务 Join 错误映射为 [`CoreError::Io`]。
fn join_io_err(path: &Path, err: tokio::task::JoinError) -> CoreError {
    CoreError::Io {
        path: path.to_path_buf(),
        source: std::io::Error::other(format!("blocking task join error: {err}")),
    }
}

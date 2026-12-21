//! Mojang `version_manifest_v2.json` 版本总清单解析、筛选、镜像拉取与本地缓存。

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::error::{CoreError, Result};
use crate::net::{MirrorProvider, ResourceKind};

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
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            fs::create_dir_all(parent).map_err(|source| io_err(parent, source))?;
        }

        let tmp_path = temp_file_path(path);
        let write_result = (|| -> std::io::Result<()> {
            let mut file = OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&tmp_path)?;
            file.write_all(content.as_bytes())?;
            file.sync_all()?;
            Ok(())
        })();

        if let Err(source) = write_result {
            let _ = fs::remove_file(&tmp_path);
            return Err(io_err(&tmp_path, source));
        }

        if let Err(source) = fs::rename(&tmp_path, path) {
            let _ = fs::remove_file(&tmp_path);
            return Err(io_err(path, source));
        }

        Ok(())
    }
}

/// 通过 [`MirrorProvider`] 从 Mojang 官方/镜像源拉取 `version_manifest_v2.json`。
pub async fn fetch_version_manifest(
    client: &reqwest::Client,
    mirror: &dyn MirrorProvider,
) -> Result<VersionManifest> {
    fetch_version_manifest_from_url(client, mirror, VERSION_MANIFEST_V2_URL).await
}

/// 从指定的官方清单 URL 经由 [`MirrorProvider`] 拉取并自动回退解析 `version_manifest_v2.json`。
pub async fn fetch_version_manifest_from_url(
    client: &reqwest::Client,
    mirror: &dyn MirrorProvider,
    official_url: &str,
) -> Result<VersionManifest> {
    let candidates = mirror.resolve_candidates(ResourceKind::VersionMetadata, official_url)?;
    if candidates.is_empty() {
        return Err(CoreError::Mirror {
            url: official_url.to_owned(),
            detail: "mirror provider returned no candidate urls".to_owned(),
        });
    }

    let mut last_url = official_url.to_owned();
    let mut last_detail = String::new();

    for candidate in candidates {
        last_url = candidate.clone();
        let response = match client.get(&candidate).send().await {
            Ok(resp) => resp,
            Err(err) => {
                last_detail = format!("request error: {err}");
                continue;
            }
        };

        let status = response.status();
        if !status.is_success() {
            last_detail = format!("unexpected http status {status}");
            continue;
        }

        let body = match response.text().await {
            Ok(text) => text,
            Err(err) => {
                last_detail = format!("failed to read response body: {err}");
                continue;
            }
        };

        match VersionManifest::from_json_str(&body) {
            Ok(manifest) => return Ok(manifest),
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

/// 优先联网拉取版本总清单并刷新本地缓存；若网络不可用且本地缓存存在，则回退读取缓存。
pub async fn fetch_version_manifest_with_cache(
    client: &reqwest::Client,
    mirror: &dyn MirrorProvider,
    official_url: &str,
    cache_path: &Path,
) -> Result<VersionManifest> {
    match fetch_version_manifest_from_url(client, mirror, official_url).await {
        Ok(manifest) => {
            manifest.save_to_file(cache_path)?;
            Ok(manifest)
        }
        Err(remote_err) => {
            if cache_path.is_file() {
                VersionManifest::load_from_file(cache_path)
            } else {
                Err(remote_err)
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

/// 生成同目录下的唯一临时文件路径。
fn temp_file_path(target: &Path) -> PathBuf {
    let file_name = target
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("version_manifest_v2.json");
    let tmp_name = format!(".{file_name}.{}.tmp", Uuid::new_v4());
    match target.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent.join(tmp_name),
        _ => PathBuf::from(tmp_name),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE_MANIFEST_JSON: &str = r#"{
        "latest": {
            "release": "1.21.4",
            "snapshot": "25w02a"
        },
        "versions": [
            {
                "id": "25w02a",
                "type": "snapshot",
                "url": "https://piston-meta.mojang.com/v1/packages/snap/25w02a.json",
                "time": "2025-01-08T13:00:00+00:00",
                "releaseTime": "2025-01-08T12:00:00+00:00",
                "sha1": "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
                "complianceLevel": 1
            },
            {
                "id": "1.21.4",
                "type": "release",
                "url": "https://piston-meta.mojang.com/v1/packages/rel/1.21.4.json",
                "time": "2024-12-03T10:12:57+00:00",
                "releaseTime": "2024-12-03T10:12:57+00:00",
                "sha1": "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb",
                "complianceLevel": 1
            },
            {
                "id": "b1.7.3",
                "type": "old_beta",
                "url": "https://piston-meta.mojang.com/v1/packages/beta/b1.7.3.json",
                "time": "2022-03-10T10:00:00+00:00",
                "releaseTime": "2011-07-08T00:00:00+00:00"
            },
            {
                "id": "a1.2.6",
                "type": "old_alpha",
                "url": "https://piston-meta.mojang.com/v1/packages/alpha/a1.2.6.json",
                "time": "2022-03-10T10:00:00+00:00",
                "releaseTime": "2010-12-03T00:00:00+00:00"
            },
            {
                "id": "future-1",
                "type": "experimental",
                "url": "https://piston-meta.mojang.com/v1/packages/exp/future-1.json",
                "time": "2026-01-01T00:00:00+00:00",
                "releaseTime": "2026-01-01T00:00:00+00:00"
            }
        ]
    }"#;

    #[test]
    fn parses_manifest_and_filters_by_version_type() -> Result<()> {
        let manifest = VersionManifest::from_json_str(SAMPLE_MANIFEST_JSON)?;
        assert_eq!(manifest.latest.release, "1.21.4");
        assert_eq!(manifest.latest.snapshot, "25w02a");
        assert_eq!(manifest.versions.len(), 5);

        let releases = manifest.filter_by_type(VersionType::Release);
        assert_eq!(releases.len(), 1);
        assert_eq!(releases[0].id, "1.21.4");
        assert_eq!(
            releases[0].sha1.as_deref(),
            Some("bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb")
        );

        let olds = manifest.filter_by_types(&[VersionType::OldBeta, VersionType::OldAlpha]);
        let old_ids: Vec<&str> = olds.iter().map(|entry| entry.id.as_str()).collect();
        assert_eq!(old_ids, vec!["b1.7.3", "a1.2.6"]);
        assert_eq!(olds[0].sha1, None);

        let unknown = manifest.find_version("future-1");
        assert!(unknown.is_some());
        if let Some(entry) = unknown {
            assert_eq!(entry.version_type, VersionType::Unknown);
        }
        Ok(())
    }

    #[test]
    fn saves_and_loads_manifest_cache_atomically() -> Result<()> {
        let manifest = VersionManifest::from_json_str(SAMPLE_MANIFEST_JSON)?;
        let dir = std::env::temp_dir().join(format!("silex-manifest-cache-{}", Uuid::new_v4()));
        let cache_file = dir.join("cache").join("version_manifest_v2.json");

        manifest.save_to_file(&cache_file)?;
        let reloaded = VersionManifest::load_from_file(&cache_file)?;
        assert_eq!(reloaded, manifest);

        let _ = fs::remove_dir_all(&dir);
        Ok(())
    }
}

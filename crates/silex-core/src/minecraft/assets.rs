//! Minecraft 资源索引（`assetIndex`）解析与 `assets/objects` 下载任务构建。

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::error::{CoreError, Result};
use crate::minecraft::version::AssetIndexInfo;
use crate::net::{DownloadTask, ExpectedHash, ResourceKind};

/// Mojang 官方游戏资源对象下载基址。
pub const MOJANG_RESOURCES_BASE_URL: &str = "https://resources.download.minecraft.net";

/// 资源索引 JSON（`assets/indexes/<id>.json`）数据模型。
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct AssetIndex {
    /// 逻辑资源路径到内容哈希/大小的映射表（使用 `BTreeMap` 保持确定性顺序）。
    #[serde(default)]
    pub objects: BTreeMap<String, AssetObject>,
    /// 远古版本（如 pre-1.6 / legacy）是否需要映射到 `assets/virtual/legacy/`。
    #[serde(rename = "virtual", default)]
    pub is_virtual: bool,
    /// 部分旧版本是否需要映射到游戏目录下的 `resources/` 文件夹。
    #[serde(default)]
    pub map_to_resources: bool,
}

/// 单个资源对象的哈希与字节大小元信息。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AssetObject {
    /// 资源文件的 SHA-1 十六进制摘要（40 位）。
    pub hash: String,
    /// 资源文件预期字节大小。
    pub size: u64,
}

/// 解析后的单个资源对象条目。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedAssetObject {
    /// 逻辑资源路径（如 `minecraft/sounds/mob/cat/meow1.ogg`）。
    pub logical_name: String,
    /// 规范化后的小写 SHA-1 摘要。
    pub hash: String,
    /// 文件预期字节数。
    pub size: u64,
    /// 相对于 `assets/` 根目录的 POSIX 路径（`objects/<hh>/<hash>`）。
    pub relative_path: String,
    /// 本地完整落盘路径（`<assets_root>/objects/<hh>/<hash>`）。
    pub local_path: PathBuf,
    /// Mojang 官方资源下载地址（`https://resources.download.minecraft.net/<hh>/<hash>`）。
    pub official_url: String,
}

impl AssetIndex {
    /// 从 JSON 字符串反序列化资源索引。
    pub fn from_json_str(raw: &str) -> Result<Self> {
        serde_json::from_str(raw).map_err(|err| CoreError::InvalidMetadata {
            detail: format!("failed to parse asset index json: {err}"),
        })
    }

    /// 从本地索引文件读取并解析资源索引。
    pub fn load_from_file(path: &Path) -> Result<Self> {
        let raw = fs::read_to_string(path).map_err(|source| CoreError::Io {
            path: path.to_path_buf(),
            source,
        })?;
        Self::from_json_str(&raw)
    }

    /// 返回索引中记录的逻辑资源对象数量。
    pub fn object_count(&self) -> usize {
        self.objects.len()
    }

    /// 计算索引中全部逻辑资源对象的累计字节大小（饱和加法防溢出）。
    pub fn total_size(&self) -> u64 {
        self.objects
            .values()
            .fold(0u64, |acc, obj| acc.saturating_add(obj.size))
    }

    /// 将全部资源对象解析为带本地路径与官方下载地址的结构化条目。
    pub fn resolve_objects(&self, assets_root: &Path) -> Result<Vec<ResolvedAssetObject>> {
        let mut resolved = Vec::with_capacity(self.objects.len());
        for (logical_name, obj) in &self.objects {
            let hash = normalize_asset_hash(&obj.hash)?;
            let prefix = &hash[..2];
            let relative_path = format!("objects/{prefix}/{hash}");
            let local_path = assets_root.join("objects").join(prefix).join(&hash);
            let official_url = format!("{MOJANG_RESOURCES_BASE_URL}/{prefix}/{hash}");
            resolved.push(ResolvedAssetObject {
                logical_name: logical_name.clone(),
                hash,
                size: obj.size,
                relative_path,
                local_path,
                official_url,
            });
        }
        Ok(resolved)
    }

    /// 生成去重后的资源对象下载任务列表（相同 SHA-1 仅生成一个任务，避免并发写冲突）。
    pub fn build_download_tasks(&self, assets_root: &Path) -> Result<Vec<DownloadTask>> {
        let mut seen_hashes = BTreeSet::new();
        let mut tasks = Vec::with_capacity(self.objects.len());

        for obj in self.objects.values() {
            let hash = normalize_asset_hash(&obj.hash)?;
            if !seen_hashes.insert(hash.clone()) {
                continue;
            }
            let prefix = &hash[..2];
            let destination = assets_root.join("objects").join(prefix).join(&hash);
            let official_url = format!("{MOJANG_RESOURCES_BASE_URL}/{prefix}/{hash}");
            let task = DownloadTask::new(ResourceKind::AssetObject, official_url, destination)
                .with_size(obj.size)
                .with_hash(ExpectedHash::sha1(hash));
            tasks.push(task);
        }

        Ok(tasks)
    }
}

/// 解析 `<assets_root>/indexes/<id>.json` 路径，并校验索引 ID 不含非法路径片段。
pub fn asset_index_file_path(assets_root: &Path, index_id: &str) -> Result<PathBuf> {
    let trimmed = index_id.trim();
    if trimmed.is_empty()
        || trimmed == "."
        || trimmed == ".."
        || trimmed.contains('/')
        || trimmed.contains('\\')
        || trimmed.contains("..")
        || trimmed.contains(':')
        || trimmed.contains('\0')
    {
        return Err(CoreError::InvalidMetadata {
            detail: format!("unsafe asset index id '{index_id}'"),
        });
    }
    Ok(assets_root.join("indexes").join(format!("{trimmed}.json")))
}

/// 根据对象 SHA-1 计算 `<assets_root>/objects/<hh>/<hash>` 本地路径。
pub fn asset_object_path(assets_root: &Path, hash: &str) -> Result<PathBuf> {
    let normalized = normalize_asset_hash(hash)?;
    let prefix = &normalized[..2];
    Ok(assets_root.join("objects").join(prefix).join(&normalized))
}

/// 根据对象 SHA-1 构造官方下载地址（`https://resources.download.minecraft.net/<hh>/<hash>`）。
pub fn asset_object_official_url(hash: &str) -> Result<String> {
    let normalized = normalize_asset_hash(hash)?;
    let prefix = &normalized[..2];
    Ok(format!("{MOJANG_RESOURCES_BASE_URL}/{prefix}/{normalized}"))
}

/// 为 `<version>.json` 中的 [`AssetIndexInfo`] 构造索引 JSON 本身的下载任务。
pub fn build_asset_index_download_task(
    info: &AssetIndexInfo,
    assets_root: &Path,
) -> Result<DownloadTask> {
    let destination = asset_index_file_path(assets_root, &info.id)?;
    let mut task = DownloadTask::new(ResourceKind::VersionMetadata, info.url.clone(), destination);
    if let Some(size) = info.size {
        task = task.with_size(size);
    }
    if let Some(sha1) = info.sha1.as_deref().filter(|s| !s.is_empty()) {
        task = task.with_hash(ExpectedHash::sha1(sha1));
    }
    Ok(task)
}

/// 校验并规范化资源对象的 40 位小写十六进制 SHA-1 摘要。
fn normalize_asset_hash(raw: &str) -> Result<String> {
    let normalized = raw.trim().to_ascii_lowercase();
    if normalized.len() != 40 || !normalized.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(CoreError::InvalidMetadata {
            detail: format!("invalid asset object sha1 hash '{raw}'"),
        });
    }
    Ok(normalized)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::net::{DefaultMirrorProvider, MirrorPolicy, MirrorProvider};

    const SAMPLE_ASSET_INDEX_JSON: &str = r#"{
        "virtual": true,
        "map_to_resources": true,
        "objects": {
            "icons/icon_16x16.png": {
                "hash": "BDF48EF6B5D0D23BBB02E17D04865216179F510A",
                "size": 3665
            },
            "minecraft/lang/zh_cn.json": {
                "hash": "ab1234567890abcdef1234567890abcdef123456",
                "size": 1024
            },
            "minecraft/lang/zh_cn_dup.json": {
                "hash": "ab1234567890abcdef1234567890abcdef123456",
                "size": 1024
            }
        }
    }"#;

    #[test]
    fn parses_asset_index_flags_and_deduplicates_download_tasks() -> Result<()> {
        let index = AssetIndex::from_json_str(SAMPLE_ASSET_INDEX_JSON)?;
        assert!(index.is_virtual);
        assert!(index.map_to_resources);
        assert_eq!(index.object_count(), 3);
        assert_eq!(index.total_size(), 3665 + 1024 + 1024);

        let assets_root = Path::new("mc").join("assets");
        let resolved = index.resolve_objects(&assets_root)?;
        assert_eq!(resolved.len(), 3);
        assert_eq!(
            resolved[0].relative_path,
            "objects/bd/bdf48ef6b5d0d23bbb02e17d04865216179f510a"
        );
        assert_eq!(
            resolved[0].local_path,
            assets_root
                .join("objects")
                .join("bd")
                .join("bdf48ef6b5d0d23bbb02e17d04865216179f510a")
        );
        assert_eq!(
            resolved[0].official_url,
            "https://resources.download.minecraft.net/bd/bdf48ef6b5d0d23bbb02e17d04865216179f510a"
        );

        let tasks = index.build_download_tasks(&assets_root)?;
        assert_eq!(tasks.len(), 2);
        assert_eq!(tasks[0].kind, ResourceKind::AssetObject);
        assert_eq!(tasks[0].expected_size, Some(3665));
        assert_eq!(
            tasks[0].expected_hash,
            Some(ExpectedHash::sha1(
                "bdf48ef6b5d0d23bbb02e17d04865216179f510a"
            ))
        );
        assert_eq!(tasks[1].expected_size, Some(1024));
        assert_eq!(
            tasks[1].expected_hash,
            Some(ExpectedHash::sha1(
                "ab1234567890abcdef1234567890abcdef123456"
            ))
        );
        Ok(())
    }

    #[test]
    fn combines_asset_object_urls_with_bmclapi_mirror_rewrite() -> Result<()> {
        let hash = "ab1234567890abcdef1234567890abcdef123456";
        let official_url = asset_object_official_url(hash)?;
        assert_eq!(
            official_url,
            "https://resources.download.minecraft.net/ab/ab1234567890abcdef1234567890abcdef123456"
        );

        let provider = DefaultMirrorProvider::new(MirrorPolicy::Auto);
        let candidates = provider.resolve_candidates(ResourceKind::AssetObject, &official_url)?;
        assert_eq!(
            candidates,
            vec![
                "https://bmclapi2.bangbang93.com/assets/ab/ab1234567890abcdef1234567890abcdef123456",
                "https://resources.download.minecraft.net/ab/ab1234567890abcdef1234567890abcdef123456",
            ]
        );
        Ok(())
    }

    #[test]
    fn rejects_invalid_hashes_and_unsafe_index_ids() {
        assert!(matches!(
            asset_object_official_url("short"),
            Err(CoreError::InvalidMetadata { .. })
        ));
        assert!(matches!(
            asset_object_official_url("zzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzz"),
            Err(CoreError::InvalidMetadata { .. })
        ));
        assert!(matches!(
            asset_index_file_path(Path::new("assets"), "../evil"),
            Err(CoreError::InvalidMetadata { .. })
        ));
    }
}
